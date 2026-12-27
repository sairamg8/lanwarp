// Android-only glue. Loaded after app.js and browse-tab.js; does nothing on desktop.
(function () {
  const bridge = window.LanWarpAndroidBridge;
  if (!bridge) return;

  const api = window.LanWarpAPI;
  const orig = Object.assign({}, api);
  let sessionLive = false;
  let pullLive = false;
  let pendingFolderResolve = null;

  const keepAlive = (label) => {
    try { bridge.startKeepAlive(label); } catch (_) { /* notification optional */ }
  };
  const releaseIfIdle = () => {
    if (sessionLive || pullLive) return;
    try { bridge.stopKeepAlive(); } catch (_) { /* already stopped */ }
  };

  function syncDestDirs(hasAccess) {
    const dir = bridge.defaultDir();
    ["receive-dir", "pull-dir"].forEach((id) => {
      const input = document.getElementById(id);
      if (!input) return;
      const cur = input.value.trim();
      if (!cur || (hasAccess && cur.includes("/Android/data/"))) {
        input.value = dir;
      }
    });
  }

  function refreshAndroidStorage() {
    const hasAccess = bridge.hasAllFilesAccess();
    const banner = document.getElementById("browse-perm-banner");
    if (banner) banner.hidden = hasAccess;
    const hasLan = typeof bridge.hasLocalNetworkAccess === "function"
      ? bridge.hasLocalNetworkAccess()
      : true;
    const radarBanner = document.getElementById("radar-perm-banner");
    if (radarBanner) radarBanner.hidden = hasLan;
    syncDestDirs(hasAccess);
    try {
      const roots = JSON.parse(bridge.storageRootsJson() || "[]");
      if (window.LanWarpBrowseTab) window.LanWarpBrowseTab.setCustomRoots(roots);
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
  api.scanPeers = async (timeoutMs) => {
    let extras = [];
    try {
      if (typeof bridge.lanBroadcastAddrsJson === "function") {
        extras = JSON.parse(bridge.lanBroadcastAddrsJson() || "[]");
      }
    } catch (_) { /* ignore malformed json */ }
    return orig.scanPeers(timeoutMs, extras);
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
    if (directory) {
      if (!bridge.hasAllFilesAccess()) {
        if (window.LanWarpApp) {
          window.LanWarpApp.showNotice(
            "Grant All Files Access to save into Downloads, Movies, or any folder.",
            "error"
          );
        }
        bridge.requestAllFilesAccess();
        return null;
      }
      if (pendingFolderResolve) pendingFolderResolve(null);
      return new Promise((resolve) => {
        pendingFolderResolve = resolve;
        bridge.pickFolder();
      });
    }
    bridge.pickFiles();
    return null;
  };
  api.pickPaths = async (directory) => {
    if (directory) return [bridge.defaultDir()];
    bridge.pickFiles();
    return [];
  };

  window.LanWarpAndroid = {
    onShared() {
      let paths = [];
      try {
        paths = JSON.parse(bridge.consumeSharedPathsJson() || "[]");
      } catch (_) {
        const single = bridge.consumeSharedPath();
        if (single) paths = [single];
      }
      if (paths.length && window.LanWarpApp) {
        window.LanWarpApp.switchTab("send");
        window.LanWarpApp.addSharePaths(paths);
      }
    },
    onFolderPicked(path) {
      const resolve = pendingFolderResolve;
      pendingFolderResolve = null;
      if (resolve) resolve(path || null);
    },
    onFolderError(msg) {
      if (window.LanWarpApp) window.LanWarpApp.showNotice(msg, "error");
      const resolve = pendingFolderResolve;
      pendingFolderResolve = null;
      if (resolve) resolve(null);
    },
    onResume() {
      refreshAndroidStorage();
    },
  };

  const folderBtn = document.getElementById("btn-pick-share-folder");
  if (folderBtn) folderBtn.hidden = true;
  const fileBtn = document.getElementById("btn-pick-share-file");
  if (fileBtn) fileBtn.textContent = "Add Files";
  const hint = document.querySelector("#send-dropzone .drop-title");
  if (hint) hint.textContent = "Pick files or use Share \u2192 LanWarp from any app";
  const grantBtn = document.getElementById("btn-grant-all-files");
  if (grantBtn) grantBtn.addEventListener("click", () => bridge.requestAllFilesAccess());
  const grantLanBtn = document.getElementById("btn-grant-local-net");
  if (grantLanBtn) grantLanBtn.addEventListener("click", () => bridge.requestLocalNetworkAccess());

  refreshAndroidStorage();
  window.LanWarpAndroid.onShared();
})();
