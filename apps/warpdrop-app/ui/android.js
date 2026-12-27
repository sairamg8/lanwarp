// Android-only glue. Loaded after app.js; does nothing on desktop.
(function () {
  const bridge = window.WarpDropAndroidBridge;
  if (!bridge) return;

  const api = window.WarpDropAPI;
  const orig = Object.assign({}, api);
  let sessionLive = false;
  let pullLive = false;

  const keepAlive = (label) => {
    try { bridge.startKeepAlive(label); } catch (_) { /* notification optional */ }
  };
  const releaseIfIdle = () => {
    if (sessionLive || pullLive) return;
    try { bridge.stopKeepAlive(); } catch (_) { /* already stopped */ }
  };

  api.startShare = async (paths) => {
    const info = await orig.startShare(paths);
    sessionLive = true;
    keepAlive("Sharing over Wi-Fi QR + QUIC P2P");
    return info;
  };
  api.startReceive = async (outDir) => {
    const info = await orig.startReceive(outDir);
    sessionLive = true;
    keepAlive("Receive dropzone active");
    return info;
  };
  api.stopSession = async () => {
    try {
      return await orig.stopSession();
    } finally {
      sessionLive = false;
      releaseIfIdle();
    }
  };
  api.pullPeer = async (ticket, outDir, streams) => {
    pullLive = true;
    keepAlive("Pulling over QUIC P2P");
    try {
      return await orig.pullPeer(ticket, outDir, streams);
    } finally {
      pullLive = false;
      releaseIfIdle();
    }
  };
  // Folder pickers return content URIs on Android; use the app's Downloads folder instead.
  // File picks are copied natively, then delivered through onShared().
  api.pickPath = async (directory) => {
    if (directory) return bridge.defaultDir();
    bridge.pickFiles();
    return null;
  };

  window.WarpDropAndroid = {
    onShared() {
      const path = bridge.consumeSharedPath();
      if (path && window.WarpDropApp) {
        window.WarpDropApp.switchTab("send");
        window.WarpDropApp.setSharePath(path);
      }
    },
  };

  const dir = bridge.defaultDir();
  ["receive-dir", "pull-dir"].forEach((id) => {
    const input = document.getElementById(id);
    if (input && !input.value) input.value = dir;
  });
  const folderBtn = document.getElementById("btn-pick-share-folder");
  if (folderBtn) folderBtn.hidden = true;
  const fileBtn = document.getElementById("btn-pick-share-file");
  if (fileBtn) fileBtn.textContent = "Pick Files";
  const hint = document.querySelector("#send-dropzone .drop-title");
  if (hint) hint.textContent = "Pick files, or use Share \u2192 WarpDrop from any app";

  window.WarpDropAndroid.onShared();
})();
