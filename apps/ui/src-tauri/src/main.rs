#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn set_app_user_model_id() {
    use windows::core::w;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Grav.YTMDesktop"));
    }
}

fn main() {
    #[cfg(windows)]
    set_app_user_model_id();

    ytmusic_ui_lib::run()
}
