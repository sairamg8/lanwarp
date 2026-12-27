use std::sync::Arc;

use lanwarp_core::p2p::PeerAnnouncement;
use lanwarp_core::wifi::{detect_default_roots, BrowseRoot, BrowseRootStatus};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;

use crate::service::{
    AppService, BrowseRootInput, BrowseSessionInfo, PullProgressEvent, PullResultInfo,
    ReceiveSessionInfo, ShareSessionInfo,
};

pub const PROGRESS_EVENT: &str = "lanwarp://progress";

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
pub async fn start_browse(
    state: State<'_, Arc<AppService>>,
    roots: Option<Vec<BrowseRootInput>>,
    read_only: Option<bool>,
) -> Result<BrowseSessionInfo, String> {
    state
        .start_browse(roots, read_only.unwrap_or(false))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_default_roots() -> Result<Vec<BrowseRootStatus>, String> {
    Ok(detect_default_roots()
        .iter()
        .map(BrowseRoot::with_status)
        .collect())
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
    extra_broadcasts: Option<Vec<String>>,
) -> Result<Vec<PeerAnnouncement>, String> {
    state
        .scan_peers(timeout_ms, extra_broadcasts)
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

#[tauri::command]
pub async fn pick_paths(app: AppHandle, directory: bool) -> Result<Vec<String>, String> {
    #[cfg(mobile)]
    {
        let _ = (app, directory);
        return Ok(Vec::new());
    }
    #[cfg(desktop)]
    {
        let (tx, rx) = oneshot::channel();
        let builder = app.dialog().file();
        if directory {
            builder.pick_folders(move |choices| {
                let list = choices
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.to_string())
                    .collect();
                let _ = tx.send(list);
            });
        } else {
            builder.pick_files(move |choices| {
                let list = choices
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.to_string())
                    .collect();
                let _ = tx.send(list);
            });
        }
        rx.await.map_err(|e| e.to_string())
    }
}
