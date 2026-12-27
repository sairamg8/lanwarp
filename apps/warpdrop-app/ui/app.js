(function () {
  const api = window.WarpDropAPI;
  const $ = (id) => document.getElementById(id);

  let selectedSharePaths = [];
  let pullActive = false;
  let lastPullPaused = false;
  let radarTimer = null;

  function formatBytes(bytes) {
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    if (!bytes || bytes < 1024) return `${Math.round(bytes || 0)} B`;
    let val = bytes;
    let idx = 0;
    while (val >= 1024 && idx + 1 < units.length) {
      val /= 1024;
      idx += 1;
    }
    return `${val.toFixed(1)} ${units[idx]}`;
  }

  function showNotice(msg, kind) {
    const el = $("notice");
    el.hidden = !msg;
    el.textContent = msg || "";
    el.className = kind ? `notice ${kind}` : "notice";
  }

  function setStatus(label, live) {
    const pill = $("session-status");
    pill.textContent = label;
    pill.className = live ? "status-pill live" : "status-pill";
    $("btn-stop-session").hidden = !live;
  }

  function renderQr(containerId, svgText) {
    const box = $(containerId);
    box.textContent = "";
    const parsed = new DOMParser().parseFromString(svgText, "image/svg+xml");
    const svg = parsed.documentElement;
    if (svg && svg.nodeName.toLowerCase() === "svg") {
      box.appendChild(document.importNode(svg, true));
    }
  }

  function switchTab(name) {
    document.querySelectorAll(".tab").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.tab === name);
    });
    ["send", "receive", "browse", "radar", "pull"].forEach((t) => {
      $(`panel-${t}`).hidden = t !== name;
    });
    if (radarTimer) {
      clearInterval(radarTimer);
      radarTimer = null;
    }
    if (name === "radar") {
      scanPeers();
      radarTimer = setInterval(scanPeers, 4000);
    } else if (name === "browse" && window.WarpDropBrowseTab) {
      window.WarpDropBrowseTab.refreshRoots();
    }
  }

  function renderShareQueue() {
    const ul = $("share-queue");
    ul.textContent = "";
    selectedSharePaths.forEach((p, idx) => {
      const li = document.createElement("li");
      li.className = "peer-row";
      const meta = document.createElement("div");
      meta.className = "peer-meta";
      const name = document.createElement("div");
      name.className = "peer-name";
      name.textContent = p.split(/[\\/]/).filter(Boolean).pop() || p;
      const sub = document.createElement("div");
      sub.className = "peer-sub";
      sub.textContent = p;
      meta.append(name, sub);

      const rm = document.createElement("button");
      rm.className = "btn btn-sm btn-ghost";
      rm.textContent = "\u00d7";
      rm.title = "Remove";
      rm.addEventListener("click", () => {
        selectedSharePaths.splice(idx, 1);
        renderShareQueue();
      });
      li.append(meta, rm);
      ul.appendChild(li);
    });
    $("btn-start-share").disabled = selectedSharePaths.length === 0;
    $("btn-clear-share").hidden = selectedSharePaths.length === 0;
  }

  function addSharePaths(paths) {
    (paths || []).forEach((p) => {
      if (p && !selectedSharePaths.includes(p)) {
        selectedSharePaths.push(p);
      }
    });
    renderShareQueue();
  }

  async function startShare() {
    if (!selectedSharePaths.length) return;
    showNotice("");
    $("btn-start-share").disabled = true;
    try {
      const info = await api.startShare(selectedSharePaths);
      renderQr("share-qr", info.qr_svg);
      $("share-root-name").textContent = info.root_name;
      $("share-stats").textContent = `${info.file_count} file(s) • ${formatBytes(info.total_bytes)}`;
      $("share-url").value = info.urls[0] || "";
      $("share-ticket").value = info.ticket;
      $("share-result").hidden = false;
      $("receive-result").hidden = true;
      $("browse-result").hidden = true;
      setStatus("Sharing", true);
    } catch (err) {
      showNotice(String(err), "error");
    } finally {
      $("btn-start-share").disabled = selectedSharePaths.length === 0;
    }
  }

  async function startReceive() {
    const outDir = $("receive-dir").value.trim();
    if (!outDir) {
      showNotice("Select a destination folder first.", "error");
      return;
    }
    showNotice("");
    try {
      const info = await api.startReceive(outDir);
      renderQr("receive-qr", info.qr_svg);
      $("receive-url").value = info.urls[0] || "";
      $("receive-result").hidden = false;
      $("share-result").hidden = true;
      $("browse-result").hidden = true;
      setStatus("Receiving", true);
    } catch (err) {
      showNotice(String(err), "error");
    }
  }

  async function stopSession() {
    try {
      await api.stopSession();
      $("share-result").hidden = true;
      $("receive-result").hidden = true;
      $("browse-result").hidden = true;
      setStatus("Idle", false);
      showNotice("Session stopped.", "ok");
    } catch (err) {
      showNotice(String(err), "error");
    }
  }

  async function scanPeers() {
    const list = $("peer-list");
    try {
      const peers = await api.scanPeers(800);
      list.textContent = "";
      if (!peers.length) {
        const li = document.createElement("li");
        li.className = "empty-row";
        li.textContent = "No active WarpDrop senders found on local Wi-Fi / LAN.";
        list.appendChild(li);
        return;
      }
      peers.forEach((peer) => {
        const li = document.createElement("li");
        li.className = "peer-row";
        const meta = document.createElement("div");
        meta.className = "peer-meta";
        const title = document.createElement("div");
        title.className = "peer-name";
        title.textContent = peer.root_name;
        const sub = document.createElement("div");
        sub.className = "peer-sub";
        sub.textContent = `${formatBytes(peer.total_bytes)} • ${peer.sender_addr || "local"}`;
        meta.append(title, sub);
        const btn = document.createElement("button");
        btn.className = "btn btn-primary";
        btn.textContent = "Pull";
        btn.addEventListener("click", () => {
          $("pull-ticket").value = peer.ticket;
          switchTab("pull");
        });
        li.append(meta, btn);
        list.appendChild(li);
      });
    } catch (err) {
      showNotice(String(err), "error");
    }
  }

  function updateProgressUI(p) {
    $("pull-progress").hidden = false;
    $("pull-status-label").textContent =
      p.status === "completed" ? "Verified with BLAKE3" :
      p.status === "paused" ? "Paused — click Resume to continue" : "Transferring...";
    if (p.status !== "paused") {
      $("pull-speed").textContent = `${formatBytes(p.bytes_per_sec)}/s`;
      $("pull-bytes").textContent = `${formatBytes(p.completed_bytes)} / ${formatBytes(p.total_bytes)}`;
      const pct = Math.max(0, Math.min(100, p.percent || 0));
      $("pull-pct").textContent = `${pct.toFixed(1)}%`;
      $("pull-bar").style.width = `${pct}%`;
    }
  }

  async function startPull() {
    const ticket = $("pull-ticket").value.trim();
    const outDir = $("pull-dir").value.trim();
    const streams = Number($("pull-streams").value) || 8;
    if (!ticket || !outDir) {
      showNotice("Enter a peer ticket and destination folder.", "error");
      return;
    }
    showNotice("");
    pullActive = true;
    lastPullPaused = false;
    $("btn-start-pull").disabled = true;
    $("btn-start-pull").textContent = "Pulling...";
    $("btn-pause-pull").hidden = false;
    $("pull-files").textContent = "";
    try {
      const result = await api.pullPeer(ticket, outDir, streams);
      result.files.forEach((f) => {
        const li = document.createElement("li");
        li.className = "peer-row mono";
        li.textContent = f;
        $("pull-files").appendChild(li);
      });
      showNotice(`Verified ${result.files.length} file(s).`, "ok");
    } catch (err) {
      const msg = String(err);
      if (msg.toLowerCase().includes("paused")) {
        lastPullPaused = true;
        showNotice("Transfer paused. Click Resume to continue from saved bitfield.", "ok");
      } else {
        showNotice(msg, "error");
      }
    } finally {
      pullActive = false;
      $("btn-pause-pull").hidden = true;
      $("btn-start-pull").disabled = false;
      $("btn-start-pull").textContent = lastPullPaused ? "Resume Pull" : "Pull Payload";
    }
  }

  function wireEvents() {
    document.querySelectorAll(".tab").forEach((btn) => {
      btn.addEventListener("click", () => switchTab(btn.dataset.tab));
    });
    document.querySelectorAll("[data-copy]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const input = $(btn.dataset.copy);
        if (!input || !input.value) return;
        await navigator.clipboard.writeText(input.value);
        const orig = btn.textContent;
        btn.textContent = "Copied";
        setTimeout(() => { btn.textContent = orig; }, 1200);
      });
    });
    $("btn-pick-share-file").addEventListener("click", async () => addSharePaths(await api.pickPaths(false)));
    $("btn-pick-share-folder").addEventListener("click", async () => addSharePaths(await api.pickPaths(true)));
    $("btn-clear-share").addEventListener("click", () => { selectedSharePaths = []; renderShareQueue(); });
    $("btn-pick-receive-dir").addEventListener("click", async () => { const p = await api.pickPath(true); if (p) $("receive-dir").value = p; });
    $("btn-pick-pull-dir").addEventListener("click", async () => { const p = await api.pickPath(true); if (p) $("pull-dir").value = p; });
    $("btn-start-share").addEventListener("click", startShare);
    $("btn-start-receive").addEventListener("click", startReceive);
    $("btn-stop-session").addEventListener("click", stopSession);
    $("btn-scan-peers").addEventListener("click", scanPeers);
    $("btn-start-pull").addEventListener("click", startPull);
    $("btn-pause-pull").addEventListener("click", () => { if (pullActive) api.cancelPull().catch((e) => showNotice(String(e), "error")); });

    api.onProgress(updateProgressUI).catch(() => {});
    api.onDragDrop((payload) => {
      if (payload && payload.paths && payload.paths.length > 0) {
        addSharePaths(payload.paths);
        switchTab("send");
      }
    }).catch(() => {});
  }

  wireEvents();
  window.WarpDropApp = {
    addSharePaths,
    setSharePath: (p) => addSharePaths(p ? [p] : []),
    switchTab,
    renderQr,
    setStatus,
    showNotice,
    formatBytes,
  };
})();
