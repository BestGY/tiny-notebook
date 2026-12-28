/// 小小记录本 - Tauri 应用核心
/// IPC 命令层：连接前端 UI 与 Rust 加密/认证后端
mod auth;
mod commands;
mod crypto;
mod encoding;
mod platform;
mod state;

pub(crate) use encoding::{b64_decode, b64_encode};
pub(crate) use state::chrono_now;
mod secure_mem;
mod share;

use platform::{cleanup_update_tmp, enforce_single_instance, flush_on_exit, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
use state::AppState;
use state::install_panic_hook;
use std::path::PathBuf;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroize;


// ── 应用入口 ──────────────────────────────────────────
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();
    cleanup_update_tmp();
    enforce_single_instance();

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 防截屏/录屏：窗口对截屏工具不可见
            #[cfg(target_os = "windows")]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(hwnd) = window.hwnd() {
                        unsafe {
                            SetWindowDisplayAffinity(hwnd.0 as isize, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关窗时先让前端把编辑框最新内容 flush 到后端，再真正销毁
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.try_state::<Mutex<AppState>>().is_none() {
                    return; // 状态尚未挂载，直接关
                }
                api.prevent_close();
                let _ = window.emit("close-flush", ());
                // 兜底：前端 1.5s 内没有调用 finish_close（如 webview 卡死），由这里强关
                let w = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(3000));
                    if w.is_visible().unwrap_or(false) {
                        let state = w.state::<Mutex<AppState>>();
                        flush_on_exit(&state);
                        let _ = w.destroy();
                    }
                });
                return;
            }
            // 窗口销毁前兜底落盘（若前端正常 flush 过，这里写的是同一份内容，无副作用）
            if let tauri::WindowEvent::Destroyed = event {
                let state = window.state::<Mutex<AppState>>();
                flush_on_exit(&state);
            }
        })
        .manage(Mutex::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            commands::vault::vault_exists,
            commands::vault::create_vault,
            commands::vault::unlock,
            commands::vault::save_content,
            commands::vault::lock_vault,
            commands::vault::get_throttle_status,
            commands::vault::check_password_strength,
            commands::vault::get_app_info,
            commands::backup::has_backup,
            commands::backup::restore_backup,
            commands::migration::export_migration_package,
            commands::migration::import_migration_package,
            commands::migration::has_preimport_backup,
            commands::migration::restore_preimport_backup,
            commands::vault::change_master_password,
            commands::vault::finish_close,
            platform::set_capture_protect,
            platform::clear_clipboard,
            commands::update::check_local_update,
            commands::settings::get_settings,
            commands::settings::set_settings,
            commands::update::check_remote_update,
            commands::update::download_and_install,
            commands::share::share_status,
            commands::share::share_init,
            commands::share::share_add_contact,
            commands::share::share_remove_contact,
            commands::share::share_encrypt,
            commands::share::share_decrypt,
            commands::share::share_reset,
            commands::keyfile::keyfile_status,
            commands::vault::app_ready,
            commands::keyfile::keyfile_enable,
            commands::keyfile::keyfile_disable,
            commands::update::install_local_update,
        ])
        .run(tauri::generate_context!())
        .expect("启动失败");
}