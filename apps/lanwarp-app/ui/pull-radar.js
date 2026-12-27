(function () {
  const api = window.LanWarpAPI;
  const $ = (id) => document.getElementById(id);

  let pullActive = false;
  let lastPullPaused = false;
  let radarTimer = null;

  function fmt(bytes) {
    return window.LanWarpApp.formatBytes(bytes);
  }

  function notice(msg, kind) {
    window.LanWarpApp.showNotice(msg, kind);
  }

  async function scanPeers() {
    const list = $("peer-list");
    try {
      const peers = await api.scanPeers(800);
      list.textContent = "";
      if (!peers.length) {
        const li = document.createElement("li");
        li.className = "empty-row";
        li.textContent = "No active LanWarp senders found on local Wi-Fi / LAN.";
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
        sub.textContent = `${fmt(peer.total_bytes)} \u2022 ${peer.sender_addr || "local"}`;
        meta.append(title, sub);
        const btn = document.createElement("button");
        btn.className = "btn btn-primary";
        btn.textContent = "Pull";
        btn.addEventListener("click", () => {
          $("pull-ticket").value = peer.ticket;
          window.LanWarpApp.switchTab("pull");
        });
        li.append(meta, btn);
        list.appendChild(li);
      });
    } catch (err) {
      notice(String(err), "error");
    }
  }

  function updateProgressUI(p) {
    $("pull-progress").hidden = false;
    $("pull-status-label").textContent =
      p.status === "completed" ? "Verified with BLAKE3" :
      p.status === "paused" ? "Paused — click Resume to continue" : "Transferring...";
    if (p.status !== "paused") {
      $("pull-speed").textContent = `${fmt(p.bytes_per_sec)}/s`;
      $("pull-bytes").textContent = `${fmt(p.completed_bytes)} / ${fmt(p.total_bytes)}`;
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
      notice("Enter a peer ticket and destination folder.", "error");
      return;
    }
    notice("");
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
      notice(`Verified ${result.files.length} file(s).`, "ok");
    } catch (err) {
      const msg = String(err);
      if (msg.toLowerCase().includes("paused")) {
        lastPullPaused = true;
        notice("Transfer paused. Click Resume to continue from saved bitfield.", "ok");
      } else {
        notice(msg, "error");
      }
    } finally {
      pullActive = false;
      $("btn-pause-pull").hidden = true;
      $("btn-start-pull").disabled = false;
      $("btn-start-pull").textContent = lastPullPaused ? "Resume Pull" : "Pull Payload";
    }
  }

  function onTabChange(name) {
    if (radarTimer) {
      clearInterval(radarTimer);
      radarTimer = null;
    }
    if (name === "radar") {
      scanPeers();
      radarTimer = setInterval(scanPeers, 4000);
    }
  }

  $("btn-scan-peers").addEventListener("click", scanPeers);
  $("btn-start-pull").addEventListener("click", startPull);
  $("btn-pause-pull").addEventListener("click", () => {
    if (pullActive) api.cancelPull().catch((e) => notice(String(e), "error"));
  });
  api.onProgress(updateProgressUI).catch(() => {});

  window.LanWarpPullRadar = { onTabChange, scanPeers };
})();
