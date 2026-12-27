pub mod commands;
pub mod service;
pub mod service_browse;
pub mod types;

use std::sync::Arc;

use service::AppService;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(AppService::new()))
        .invoke_handler(tauri::generate_handler![
            commands::start_share,
            commands::start_receive,
            commands::start_browse,
            commands::list_default_roots,
            commands::stop_session,
            commands::scan_peers,
            commands::pull_peer,
            commands::cancel_pull,
            commands::pick_path,
            commands::pick_paths,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WarpDrop");
}
