// Android-only glue. Loaded after app.js and browse-tab.js; does nothing on desktop.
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

  function refreshAndroidStorage() {
    const hasAccess = bridge.hasAllFilesAccess();
    const banner = document.getElementById("browse-perm-banner");
    if (banner) banner.hidden = hasAccess;
    try {
      const roots = JSON.parse(bridge.storageRootsJson() || "[]");
      if (window.WarpDropBrowseTab) window.WarpDropBrowseTab.setCustomRoots(roots);
    } catch (_) { /* ignore malformed json */ }
  }

  api.startShare = async (paths) => {
    const info = await orig.startShare(paths);
    sessionLive = true;
    keepAlive("Sharing over Wi-Fi ZIP + QUIC P2P");
    return info;
  };
  api.startReceive = async (outDir) => {
    const info = await orig.startReceive(outDir);
    sessionLive = true;
    keepAlive("Receive dropzone active");
    return info;
  };
  api.startBrowse = async (roots, readOnly) => {
    const useRoots = roots && roots.length ? roots : JSON.parse(bridge.storageRootsJson() || "[]");
    const info = await orig.startBrowse(useRoots, readOnly);
    sessionLive = true;
    keepAlive("Wi-Fi File Manager active");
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
  api.pickPath = async (directory) => {
    if (directory) return bridge.defaultDir();
    bridge.pickFiles();
    return null;
  };
  api.pickPaths = async (directory) => {
    if (directory) return [bridge.defaultDir()];
    bridge.pickFiles();
    return [];
  };

  window.WarpDropAndroid = {
    onShared() {
      let paths = [];
      try {
        paths = JSON.parse(bridge.consumeSharedPathsJson() || "[]");
      } catch (_) {
        const single = bridge.consumeSharedPath();
        if (single) paths = [single];
      }
      if (paths.length && window.WarpDropApp) {
        window.WarpDropApp.switchTab("send");
        window.WarpDropApp.addSharePaths(paths);
      }
    },
    onResume() {
      refreshAndroidStorage();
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
  if (fileBtn) fileBtn.textContent = "Add Files";
  const hint = document.querySelector("#send-dropzone .drop-title");
  if (hint) hint.textContent = "Pick files or use Share \u2192 WarpDrop from any app";
  const grantBtn = document.getElementById("btn-grant-all-files");
  if (grantBtn) grantBtn.addEventListener("click", () => bridge.requestAllFilesAccess());

  refreshAndroidStorage();
  window.WarpDropAndroid.onShared();
})();
