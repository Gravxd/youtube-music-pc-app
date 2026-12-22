; YTM Desktop Windows 11 Per-User Installer (no UAC admin prompt required)
#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif

[Setup]
AppId={{D4B7A319-8C2E-4F6B-9E15-2A7D4F6C8B31}
AppName=YTM Desktop
AppVersion={#AppVersion}
AppVerName=YTM Desktop {#AppVersion}
AppPublisher=Grav
AppPublisherURL=https://github.com/Gravxd/youtube-music-pc-app
AppSupportURL=https://github.com/Gravxd/youtube-music-pc-app/issues
AppUpdatesURL=https://github.com/Gravxd/youtube-music-pc-app/releases
DefaultDirName={localappdata}\Programs\YTM Desktop
DefaultGroupName=YTM Desktop
DisableWelcomePage=no
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputDir=..\release-out
OutputBaseFilename=YTMDesktop-Setup
SetupIconFile=..\apps\ui\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\icon.ico
UninstallDisplayName=YTM Desktop
Compression=lzma2/fast
SolidCompression=no
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a Desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start YTM Desktop Background automatically when Windows starts"; GroupDescription: "Startup:"

[Files]
Source: "..\target\release\ytmusic-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\ytmusic-background.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\apps\ui\src-tauri\icons\icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\YTM Desktop"; Filename: "{app}\ytmusic-ui.exe"; IconFilename: "{app}\icon.ico"; AppUserModelID: "Grav.YTMDesktop"
Name: "{group}\Uninstall YTM Desktop"; Filename: "{uninstallexe}"
Name: "{autodesktop}\YTM Desktop"; Filename: "{app}\ytmusic-ui.exe"; IconFilename: "{app}\icon.ico"; AppUserModelID: "Grav.YTMDesktop"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Grav.YTMDesktop"; ValueType: string; ValueName: "DisplayName"; ValueData: "YTM Desktop"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Grav.YTMDesktop"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\icon.ico"
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Grav.YTMDesktop"; ValueType: string; ValueName: "IconBackgroundColor"; ValueData: "FF131418"
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "YTM Desktop"; ValueData: """{app}\ytmusic-background.exe"""; Flags: uninsdeletevalue; Tasks: startup

[UninstallDelete]
Type: files; Name: "{userappdata}\grav\YTMDesktop\data\google_auth.dpapi"
Type: files; Name: "{userappdata}\grav\YTMDesktop\data\auth.epoch"
Type: files; Name: "{userappdata}\grav\YTMDesktop\data\ipc.token"
Type: files; Name: "{userappdata}\grav\YTMDesktop\data\.yt_ck_*.tmp"
Type: filesandordirs; Name: "{userappdata}\grav\YTMDesktop\data\auth_profile"

[Run]
Filename: "{app}\ytmusic-background.exe"; Flags: nowait runhidden
Filename: "{app}\ytmusic-ui.exe"; Description: "Launch YTM Desktop"; Flags: nowait postinstall skipifsilent

[Code]
function InitializeSetup(): Boolean;
var
  ResultCode: Integer;
begin
  Exec('taskkill.exe', '/F /IM ytmusic-ui.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/F /IM ytmusic-background.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    Exec('taskkill.exe', '/F /IM ytmusic-ui.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Exec('taskkill.exe', '/F /IM ytmusic-background.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
end;
