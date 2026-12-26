param(
    [switch]$Rebuild,
    [switch]$NoRelaunch,
    [switch]$LaunchUi,
    [switch]$NoDesktopShortcut
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$installDir = Join-Path $env:LOCALAPPDATA "Programs\YTM Desktop"
$releaseDir = Join-Path $repoRoot "target\release"
$iconSrc = Join-Path $repoRoot "apps\ui\src-tauri\icons\icon.ico"
$aumid = "Grav.YTMDesktop"
$appName = "YTM Desktop"
$version = "0.3.2"

# Read version dynamically from workspace Cargo.toml
$cargoToml = Get-Content (Join-Path $repoRoot "Cargo.toml") -Raw
if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
}

if ($Rebuild) {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    Push-Location (Join-Path $repoRoot "apps\ui")
    bun run build | Out-Null
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "UI build failed" }
    Pop-Location

    Push-Location $repoRoot
    cargo build --release -p ytmusic-daemon
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "ytmusic-background release build failed" }
    cargo build --release -p ytmusic-ui --features custom-protocol
    if ($LASTEXITCODE -ne 0) { Pop-Location; throw "ytmusic-ui release build failed" }
    Pop-Location
}

$uiSrc = Join-Path $releaseDir "ytmusic-ui.exe"
$bgSrc = Join-Path $releaseDir "ytmusic-background.exe"
if (-not (Test-Path $uiSrc) -or -not (Test-Path $bgSrc)) {
    throw "Release binaries not found in $releaseDir. Run with -Rebuild first."
}

$uiWasRunning = $null -ne (Get-Process -Name "ytmusic-ui" -ErrorAction SilentlyContinue)

# Gracefully stop running background daemon via authenticated IPC
try {
    $tokCandidates = @(
        (Join-Path $env:APPDATA "grav\YTMDesktop\data\ipc.token"),
        (Join-Path $env:APPDATA "grav\YouTubeMusicV2\data\ipc.token"),
        (Join-Path $env:APPDATA "tempo\Tempo\data\ipc.token")
    )
    $tokPath = $tokCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($tokPath) {
        $tok = (Get-Content $tokPath -Raw).Trim()
        Invoke-RestMethod -Uri "http://127.0.0.1:47831/command" -Method Post -Headers @{ "X-YTMV2-Token" = $tok } -Body '{"type":"shutdown"}' -ContentType "application/json" -TimeoutSec 2 | Out-Null
    }
} catch {}

for ($i = 0; $i -lt 15; $i++) {
    $running = Get-Process -Name "ytmusic-ui","ytmusic-background","tempo-ui","tempo-background" -ErrorAction SilentlyContinue
    if (-not $running) { break }
    if ($i -ge 3) {
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 200
}
Start-Sleep -Milliseconds 250

# Migrate existing local data/vault seamlessly from previous folder names if present
$newData = Join-Path $env:APPDATA "grav\YTMDesktop\data"
if (-not (Test-Path (Join-Path $newData "google_auth.dpapi"))) {
    foreach ($legacyData in @(
        (Join-Path $env:APPDATA "grav\YouTubeMusicV2\data"),
        (Join-Path $env:APPDATA "tempo\Tempo\data")
    )) {
        if (Test-Path $legacyData) {
            New-Item -ItemType Directory -Force -Path $newData | Out-Null
            Copy-Item -Path "$legacyData\*" -Destination $newData -Recurse -Force -ErrorAction SilentlyContinue
            if (Test-Path (Join-Path $newData "tempo.db")) {
                Move-Item (Join-Path $newData "tempo.db") (Join-Path $newData "ytmusic.db") -Force -ErrorAction SilentlyContinue
            }
            break
        }
    }
}
$oldAuthProfile = Join-Path $env:APPDATA "grav\YouTubeMusicV2\data\auth_profile"
$newAuthProfile = Join-Path $env:APPDATA "grav\YTMDesktop\data\auth_profile"
if ((Test-Path $oldAuthProfile) -and -not (Test-Path $newAuthProfile)) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $newAuthProfile) | Out-Null
    Move-Item -Path $oldAuthProfile -Destination $newAuthProfile -Force -ErrorAction SilentlyContinue
}

# Clean up previous "YouTube Music V2" shortcuts, registry entries, and install dir
Remove-Item (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\YouTube Music V2.lnk") -Force -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath("Desktop")) "YouTube Music V2.lnk") -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "YouTube Music V2" -ErrorAction SilentlyContinue
Remove-Item -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\YouTubeMusicV2" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path "HKCU:\Software\Classes\AppUserModelId\Grav.YouTubeMusicV2" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path (Join-Path $env:LOCALAPPDATA "Programs\YouTube Music V2") -Recurse -Force -ErrorAction SilentlyContinue

# Install binaries & icon to %LOCALAPPDATA%\Programs\YTM Desktop
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
Remove-Item (Join-Path $installDir "tempo-ui.exe"),(Join-Path $installDir "tempo-background.exe") -Force -ErrorAction SilentlyContinue
Copy-Item $uiSrc (Join-Path $installDir "ytmusic-ui.exe") -Force
Copy-Item $bgSrc (Join-Path $installDir "ytmusic-background.exe") -Force
if (Test-Path $iconSrc) {
    Copy-Item $iconSrc (Join-Path $installDir "icon.ico") -Force
}

$installedUi = Join-Path $installDir "ytmusic-ui.exe"
$installedBg = Join-Path $installDir "ytmusic-background.exe"
$installedIcon = Join-Path $installDir "icon.ico"
$uninstallScript = Join-Path $installDir "uninstall.ps1"

# Write clean per-user uninstaller (also removes stored Google session & auth profile)
@'
$ErrorActionPreference = "SilentlyContinue"
Get-Process -Name "ytmusic-ui","ytmusic-background" | Stop-Process -Force
Start-Sleep -Milliseconds 400
$dataDir = Join-Path $env:APPDATA "grav\YTMDesktop\data"
Remove-Item (Join-Path $dataDir "google_auth.dpapi"),(Join-Path $dataDir "auth.epoch"),(Join-Path $dataDir "ipc.token") -Force
Get-ChildItem -Path $dataDir -Filter ".yt_ck_*.tmp" | Remove-Item -Force
Remove-Item (Join-Path $dataDir "auth_profile") -Recurse -Force
Remove-Item (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\YTM Desktop.lnk") -Force
Remove-Item (Join-Path ([Environment]::GetFolderPath("Desktop")) "YTM Desktop.lnk") -Force
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "YTM Desktop"
Remove-Item -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\YTMDesktop" -Recurse -Force
Remove-Item -Path "HKCU:\Software\Classes\AppUserModelId\Grav.YTMDesktop" -Recurse -Force
Remove-Item -Path (Join-Path $env:LOCALAPPDATA "Programs\YTM Desktop") -Recurse -Force
'@ | Set-Content -Path $uninstallScript -Encoding UTF8

# Helper to stamp System.AppUserModel.ID onto .lnk shortcuts so Windows 11 taskbar pinning,
# Start Menu search, and SMTC media controls all unify under Grav.YTMDesktop.
$csType = @"
using System;
using System.Runtime.InteropServices;

public static class ShortcutAumid {
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct PropertyKey {
        public Guid fmtid;
        public uint pid;
    }

    [StructLayout(LayoutKind.Explicit)]
    public struct PropVariant {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr ptr;
    }

    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    private class ShellLink {}

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("0000010b-0000-0000-C000-000000000046")]
    private interface IPersistFile {
        void GetClassID(out Guid pClassID);
        int IsDirty();
        void Load([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, uint dwMode);
        void Save([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, [MarshalAs(UnmanagedType.Bool)] bool fRemember);
        void SaveCompleted([MarshalAs(UnmanagedType.LPWStr)] string pszFileName);
        void GetCurFile([MarshalAs(UnmanagedType.LPWStr)] out string ppszFileName);
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
    private interface IPropertyStore {
        int GetCount(out uint cProps);
        int GetAt(uint iProp, out PropertyKey pkey);
        int GetValue(ref PropertyKey key, out PropVariant pv);
        int SetValue(ref PropertyKey key, ref PropVariant pv);
        int Commit();
    }

    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PropVariant pvar);

    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

    public static void SetAumid(string lnkPath, string aumid) {
        var link = new ShellLink();
        var file = (IPersistFile)link;
        file.Load(lnkPath, 2); // STGM_READWRITE
        var store = (IPropertyStore)link;
        var key = new PropertyKey {
            fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"),
            pid = 5
        };
        var pv = new PropVariant {
            vt = 31, // VT_LPWSTR
            ptr = Marshal.StringToCoTaskMemUni(aumid)
        };
        try {
            Marshal.ThrowExceptionForHR(store.SetValue(ref key, ref pv));
            Marshal.ThrowExceptionForHR(store.Commit());
            file.Save(lnkPath, true);
        } finally {
            PropVariantClear(ref pv);
            Marshal.ReleaseComObject(store);
            Marshal.ReleaseComObject(file);
            Marshal.ReleaseComObject(link);
        }
    }
}
"@
if (-not ("ShortcutAumid" -as [type])) {
    Add-Type -TypeDefinition $csType
}

# Create Start Menu & Desktop shortcuts stamped with AppUserModelID = Grav.YTMDesktop
$wsh = New-Object -ComObject WScript.Shell
$shortcuts = @(
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\YTM Desktop.lnk")
)
if (-not $NoDesktopShortcut) {
    $shortcuts += (Join-Path ([Environment]::GetFolderPath("Desktop")) "YTM Desktop.lnk")
}

foreach ($lnk in $shortcuts) {
    $s = $wsh.CreateShortcut($lnk)
    $s.TargetPath = $installedUi
    $s.WorkingDirectory = $installDir
    if (Test-Path $installedIcon) {
        $s.IconLocation = $installedIcon
    }
    $s.Description = "YTM Desktop - Fast, native desktop client for YouTube Music by Grav."
    $s.Save()
    [ShortcutAumid]::SetAumid($lnk, $aumid)
}

# Register AppUserModelId metadata for Windows 11 shell / notifications / SMTC
$aumidKey = "HKCU:\Software\Classes\AppUserModelId\$aumid"
New-Item -Path $aumidKey -Force | Out-Null
Set-ItemProperty -Path $aumidKey -Name "DisplayName" -Value $appName
Set-ItemProperty -Path $aumidKey -Name "IconUri" -Value $installedIcon
Set-ItemProperty -Path $aumidKey -Name "IconBackgroundColor" -Value "FF030303"

# Register App Path so Win+R -> "ytmusic" works cleanly
$appPathKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\ytmusic.exe"
New-Item -Path $appPathKey -Force | Out-Null
Set-ItemProperty -Path $appPathKey -Name "(Default)" -Value $installedUi
Set-ItemProperty -Path $appPathKey -Name "Path" -Value $installDir

# Register Apps & Features metadata (Publisher: Grav)
$sizeKb = [int][math]::Ceiling(((Get-ChildItem $installDir -Recurse -File | Measure-Object -Property Length -Sum).Sum) / 1024)
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\YTMDesktop"
New-Item -Path $uninstallKey -Force | Out-Null
Set-ItemProperty -Path $uninstallKey -Name "DisplayName" -Value $appName
Set-ItemProperty -Path $uninstallKey -Name "DisplayVersion" -Value $version
Set-ItemProperty -Path $uninstallKey -Name "Publisher" -Value "Grav"
Set-ItemProperty -Path $uninstallKey -Name "InstallLocation" -Value $installDir
Set-ItemProperty -Path $uninstallKey -Name "DisplayIcon" -Value $installedIcon
Set-ItemProperty -Path $uninstallKey -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$uninstallScript`""
Set-ItemProperty -Path $uninstallKey -Name "EstimatedSize" -Value $sizeKb -Type DWord
Set-ItemProperty -Path $uninstallKey -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name "NoRepair" -Value 1 -Type DWord

# Flush Windows Shell icon cache so updated taskbar/Start Menu icons appear immediately
[ShortcutAumid]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host "$appName v$version (Publisher: Grav, AUMID: $aumid) silently installed to $installDir"

if (-not $NoRelaunch) {
    $shell = New-Object -ComObject Shell.Application
    $shell.ShellExecute($installedBg, "", $installDir, "open", 0)

    if ($LaunchUi -or $uiWasRunning) {
        Start-Sleep -Milliseconds 500
        $startLnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\YTM Desktop.lnk"
        if (Test-Path $startLnk) {
            $shell.ShellExecute($startLnk, "", $installDir, "open", 1)
        } else {
            $shell.ShellExecute($installedUi, "", $installDir, "open", 1)
        }
    }
}
