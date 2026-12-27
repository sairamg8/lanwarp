(function () {
  const api = window.LanWarpAPI;
  const $ = (id) => document.getElementById(id);

  let selectedSharePaths = [];
  let activeMode = null;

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

  function setToggleBtn(id, active, startLabel, stopLabel) {
    const btn = $(id);
    if (!btn) return;
    btn.textContent = active ? stopLabel : startLabel;
    btn.classList.toggle("btn-danger", active);
    btn.classList.toggle("btn-primary", !active);
  }

  function setActiveMode(mode) {
    activeMode = mode || null;
    setToggleBtn("btn-start-share", activeMode === "share", "Start Sharing", "Stop Sharing");
    setToggleBtn("btn-start-receive", activeMode === "receive", "Start Dropzone", "Stop Dropzone");
    setToggleBtn(
      "btn-start-browse",
      activeMode === "browse",
      "Start Wi-Fi File Manager",
      "Stop Wi-Fi File Manager"
    );
    $("btn-start-share").disabled =
      activeMode !== "share" && selectedSharePaths.length === 0;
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
    if (window.LanWarpPullRadar) {
      window.LanWarpPullRadar.onTabChange(name);
    }
    if (name === "browse" && window.LanWarpBrowseTab) {
      window.LanWarpBrowseTab.refreshRoots();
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
    $("btn-start-share").disabled =
      activeMode !== "share" && selectedSharePaths.length === 0;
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

  async function stopSession() {
    try {
      await api.stopSession();
      $("share-result").hidden = true;
      $("receive-result").hidden = true;
      $("browse-result").hidden = true;
      setActiveMode(null);
      setStatus("Idle", false);
      showNotice("Session stopped.", "ok");
    } catch (err) {
      showNotice(String(err), "error");
    }
  }

  async function startShare() {
    if (activeMode === "share") {
      await stopSession();
      return;
    }
    if (!selectedSharePaths.length) return;
    showNotice("");
    $("btn-start-share").disabled = true;
    try {
      const info = await api.startShare(selectedSharePaths);
      renderQr("share-qr", info.qr_svg);
      $("share-root-name").textContent = info.root_name;
      $("share-stats").textContent = `${info.file_count} file(s) \u2022 ${formatBytes(info.total_bytes)}`;
      $("share-url").value = (info.short_urls && info.short_urls[0]) || info.urls[0] || "";
      $("share-pin").value = info.pin || "";
      $("share-ticket").value = info.ticket;
      $("share-result").hidden = false;
      $("receive-result").hidden = true;
      $("browse-result").hidden = true;
      setActiveMode("share");
      setStatus("Sharing", true);
    } catch (err) {
      showNotice(String(err), "error");
    } finally {
      $("btn-start-share").disabled =
        activeMode !== "share" && selectedSharePaths.length === 0;
    }
  }

  async function startReceive() {
    if (activeMode === "receive") {
      await stopSession();
      return;
    }
    const outDir = $("receive-dir").value.trim();
    if (!outDir) {
      showNotice("Select a destination folder first.", "error");
      return;
    }
    showNotice("");
    try {
      const info = await api.startReceive(outDir);
      renderQr("receive-qr", info.qr_svg);
      $("receive-url").value = (info.short_urls && info.short_urls[0]) || info.urls[0] || "";
      $("receive-pin").value = info.pin || "";
      $("receive-result").hidden = false;
      $("share-result").hidden = true;
      $("browse-result").hidden = true;
      setActiveMode("receive");
      setStatus("Receiving", true);
    } catch (err) {
      showNotice(String(err), "error");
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

    api.onDragDrop((payload) => {
      if (payload && payload.paths && payload.paths.length > 0) {
        addSharePaths(payload.paths);
        switchTab("send");
      }
    }).catch(() => {});
  }

  wireEvents();
  window.LanWarpApp = {
    addSharePaths,
    setSharePath: (p) => addSharePaths(p ? [p] : []),
    switchTab,
    renderQr,
    setStatus,
    setActiveMode,
    getActiveMode: () => activeMode,
    stopSession,
    showNotice,
    formatBytes,
  };
})();
