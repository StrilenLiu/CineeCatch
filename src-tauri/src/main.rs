// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // On Debian / Raspberry Pi OS Wayland (labwc / wayfire + wf-panel-pi) where XWayland (`DISPLAY`) is active,
    // preferring XWayland (`GDK_BACKEND=x11`) enables BOTH StatusNotifierItem & XEmbed tray fallback,
    // reliable taskbar/window icons, xcap screen capture, and global shortcuts without invisible Wayland trays!
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var_os("DISPLAY").is_some()
            && std::env::var_os("GDK_BACKEND").is_none()
        {
            std::env::set_var("GDK_BACKEND", "x11");
        }
    }
    cineecatch_lib::run()
}
