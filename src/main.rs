#![windows_subsystem = "windows"]

mod clipboard;
mod config;
mod memos;
mod renderer;
mod settings_ui;
mod timeutil;
mod ui;
mod worker;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    // Prevent duplicate tray instances; pop up existing window if already running
    let _mutex = unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\BianxieMemosQuickNoteMutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            ui::notify_existing_instance();
            return;
        }
        handle
    };

    let (cfg, cfg_path, needs_setup) = config::AppConfig::load_or_default();
    if let Err(err) = ui::run(cfg, cfg_path, needs_setup) {
        ui::show_error_dialog(&err);
    }
}
