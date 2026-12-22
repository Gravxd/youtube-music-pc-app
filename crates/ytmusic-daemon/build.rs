fn main() {
    println!("cargo:rerun-if-changed=../../apps/ui/src-tauri/icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = tauri_winres::WindowsResource::new();
        res.set_icon("../../apps/ui/src-tauri/icons/icon.ico");
        res.set("FileDescription", "YTM Desktop Background");
        res.set("ProductName", "YTM Desktop");
        res.set("CompanyName", "Grav");
        res.set("LegalCopyright", "Copyright (c) Grav");
        res.set("OriginalFilename", "ytmusic-background.exe");
        res.set("InternalName", "YTM Desktop Background");
        if let Err(e) = res.compile() {
            println!("cargo:warning=failed embedding Windows resource: {e}");
        }
    }
}
