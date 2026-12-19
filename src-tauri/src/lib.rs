mod browser;
mod commands;
mod conflict_engine;
mod models;
mod paths;
mod proc;
mod repo_path;
mod scan;
mod store;
mod update_records;
mod vcs;

#[cfg(test)]
mod tests;

use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{TrayIconBuilder, TrayIconEvent},
    Manager, WindowEvent,
};
use models::Settings;
use store::Store;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // 数据目录：便携版跟随 exe（exe\data），标准版在 %APPDATA%
            let dir = paths::data_root();
            // 前端初始化时由 load_settings 从磁盘加载；错误可在窗口中提示、修复后重试。
            app.manage(Store::new(dir));
            app.manage(Mutex::new(Settings::default()));

            // 系统托盘
            let show = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            TrayIconBuilder::with_id("main-tray")
                .icon(
                    app.default_window_icon()
                        .expect("缺少窗口图标")
                        .clone(),
                )
                .tooltip("CodeMgr 项目管理")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭窗口时隐藏到托盘，托盘菜单"退出"才真正退出
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::load_projects,
            commands::save_projects,
            commands::load_settings,
            commands::save_settings,
            commands::detect_vcs,
            commands::detect_many_vcs,
            commands::scan_repositories,
            commands::get_status,
            commands::get_diff,
            commands::get_log,
            commands::get_conflict,
            commands::resolve_and_mark,
            commands::get_pending_mark,
            commands::retry_mark_resolved,
            commands::commit,
            commands::push,
            commands::pull,
            commands::check_remote_svn,
            commands::open_in,
            commands::detect_tools,
            commands::open_repo_home,
            commands::get_remote_url,
            commands::get_data_info,
            commands::open_external,
            commands::predict_pull_conflicts,
            commands::auto_resolve_conflicts,
            commands::resolve_manual_side,
            commands::unresolve_conflict,
            commands::diagnose,
            commands::undo_last_commit,
            commands::append_auto_log,
            commands::get_auto_log,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
