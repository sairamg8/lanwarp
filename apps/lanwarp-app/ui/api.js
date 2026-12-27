(function () {
  function getTauri() {
    if (!window.__TAURI__ || !window.__TAURI__.core) {
      throw new Error("Tauri runtime unavailable");
    }
    return window.__TAURI__;
  }

  window.LanWarpAPI = {
    startShare: (paths) => getTauri().core.invoke("start_share", { paths }),
    startReceive: (outDir) => getTauri().core.invoke("start_receive", { outDir }),
    startBrowse: (roots, readOnly) => getTauri().core.invoke("start_browse", { roots, readOnly }),
    listDefaultRoots: () => getTauri().core.invoke("list_default_roots"),
    stopSession: () => getTauri().core.invoke("stop_session"),
    scanPeers: (timeoutMs, extraBroadcasts) =>
      getTauri().core.invoke("scan_peers", { timeoutMs, extraBroadcasts }),
    pullPeer: (ticket, outDir, streams) =>
      getTauri().core.invoke("pull_peer", { ticket, outDir, streams }),
    cancelPull: () => getTauri().core.invoke("cancel_pull"),
    pickPath: (directory) => getTauri().core.invoke("pick_path", { directory }),
    pickPaths: (directory) => getTauri().core.invoke("pick_paths", { directory }),
    onProgress: (handler) => getTauri().event.listen("lanwarp://progress", (e) => handler(e.payload)),
    onDragDrop: (handler) => getTauri().event.listen("tauri://drag-drop", (e) => handler(e.payload)),
  };
})();
