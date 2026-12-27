use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;
use warpdrop_core::p2p::PeerAnnouncement;

use crate::service::{
    AppService, PullProgressEvent, PullResultInfo, ReceiveSessionInfo, ShareSessionInfo,
};

pub const PROGRESS_EVENT: &str = "warpdrop://progress";

#[tauri::command]
pub async fn start_share(
    state: State<'_, Arc<AppService>>,
    paths: Vec<String>,
) -> Result<ShareSessionInfo, String> {
    state.start_share(paths).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_receive(
    state: State<'_, Arc<AppService>>,
    out_dir: String,
) -> Result<ReceiveSessionInfo, String> {
    state
        .start_receive(out_dir)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn stop_session(state: State<'_, Arc<AppService>>) -> Result<(), String> {
    state.stop_session().await;
    Ok(())
}

#[tauri::command]
pub async fn scan_peers(
    state: State<'_, Arc<AppService>>,
    timeout_ms: Option<u64>,
) -> Result<Vec<PeerAnnouncement>, String> {
    state
        .scan_peers(timeout_ms)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pull_peer(
    app: AppHandle,
    state: State<'_, Arc<AppService>>,
    ticket: String,
    out_dir: String,
    streams: Option<usize>,
) -> Result<PullResultInfo, String> {
    state
        .pull_peer(ticket, out_dir, streams, move |event| {
            let _ = app.emit(PROGRESS_EVENT, event);
        })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cancel_pull(
    app: AppHandle,
    state: State<'_, Arc<AppService>>,
) -> Result<bool, String> {
    let cancelled = state.cancel_pull().await;
    if cancelled {
        let _ = app.emit(
            PROGRESS_EVENT,
            PullProgressEvent {
                completed_bytes: 0,
                total_bytes: 0,
                bytes_per_sec: 0.0,
                percent: 0.0,
                status: "paused".to_string(),
            },
        );
    }
    Ok(cancelled)
}

#[tauri::command]
pub async fn pick_path(app: AppHandle, directory: bool) -> Result<Option<String>, String> {
    let (tx, rx) = oneshot::channel();
    let builder = app.dialog().file();
    if directory {
        // Folder picking is desktop-only; Android's ui/android.js supplies a default folder.
        #[cfg(desktop)]
        builder.pick_folder(move |choice| {
            let _ = tx.send(choice.map(|p| p.to_string()));
        });
        #[cfg(mobile)]
        {
            drop(builder);
            let _ = tx.send(None);
        }
    } else {
        builder.pick_file(move |choice| {
            let _ = tx.send(choice.map(|p| p.to_string()));
        });
    }
    rx.await.map_err(|e| e.to_string())
}
