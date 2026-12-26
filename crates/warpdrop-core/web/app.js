(function () {
  var TOKEN = window.WARPDROP_TOKEN;
  var PARALLEL_WORKERS = 4;

  var elSubtitle = document.getElementById("mode-subtitle");
  var elSharePanel = document.getElementById("share-panel");
  var elReceivePanel = document.getElementById("receive-panel");

  function fmtBytes(bytes) {
    if (bytes < 1024) return bytes + " B";
    var units = ["KB", "MB", "GB", "TB"];
    var val = bytes;
    var u = -1;
    do {
      val /= 1024;
      u++;
    } while (val >= 1024 && u < units.length - 1);
    return val.toFixed(val >= 100 ? 0 : 1) + " " + units[u];
  }

  function renderShareMode(manifest) {
    elSubtitle.textContent = "Download directly over Wi-Fi / LAN (supports pause & resume)";
    elSharePanel.hidden = false;
    document.getElementById("share-root-name").textContent = manifest.root_name;
    document.getElementById("share-summary").textContent =
      manifest.files.length + " file(s) • " + fmtBytes(manifest.total_bytes);

    var list = document.getElementById("share-files");
    list.innerHTML = "";
    manifest.files.forEach(function (file, idx) {
      var li = document.createElement("li");
      li.className = "file-row";
      li.innerHTML =
        '<div class="file-meta">' +
        '<div class="file-name"></div>' +
        '<div class="file-sub"></div>' +
        "</div>" +
        '<a class="dl-btn" download>Download</a>';
      li.querySelector(".file-name").textContent = file.rel_path;
      li.querySelector(".file-sub").textContent =
        fmtBytes(file.size) + " • blake3:" + file.file_hash.slice(0, 12);
      li.querySelector(".dl-btn").href = "/api/" + TOKEN + "/file/" + idx;
      list.appendChild(li);
    });
  }

  async function uploadSingleFile(file) {
    var card = document.getElementById("progress-card");
    var elName = document.getElementById("active-filename");
    var elSpeed = document.getElementById("speed-label");
    var elFill = document.getElementById("bar-fill");
    var elBytes = document.getElementById("bytes-label");
    var elEta = document.getElementById("eta-label");

    card.hidden = false;
    elName.textContent = file.name;

    var initRes = await fetch("/api/" + TOKEN + "/upload/init", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        filename: file.name,
        size: file.size,
        last_modified: file.lastModified || 0
      })
    });
    if (!initRes.ok) throw new Error("Upload init failed: HTTP " + initRes.status);
    var session = await initRes.json();

    var chunkSize = session.chunk_size;
    var queue = session.missing_chunks.slice();
    var alreadyDoneChunks = session.total_chunks - queue.length;
    var doneBytes = Math.min(file.size, alreadyDoneChunks * chunkSize);
    var sentThisRun = 0;
    var t0 = performance.now();

    function refreshUi() {
      var pct = file.size === 0 ? 100 : Math.min(100, (doneBytes / file.size) * 100);
      elFill.style.width = pct.toFixed(1) + "%";
      elBytes.textContent = fmtBytes(doneBytes) + " / " + fmtBytes(file.size);
      var elapsedSec = Math.max(0.05, (performance.now() - t0) / 1000);
      var bps = sentThisRun / elapsedSec;
      elSpeed.textContent = fmtBytes(bps) + "/s";
      var rem = Math.max(0, file.size - doneBytes);
      elEta.textContent = bps > 0 ? "ETA " + Math.ceil(rem / bps) + "s" : "--";
    }
    refreshUi();

    async function worker() {
      while (queue.length > 0) {
        var idx = queue.shift();
        var start = idx * chunkSize;
        var end = Math.min(file.size, start + chunkSize);
        var blob = file.slice(start, end);

        var attempts = 0;
        while (true) {
          attempts++;
          try {
            var putRes = await fetch(
              "/api/" + TOKEN + "/upload/" + session.upload_id + "/chunk/" + idx,
              { method: "PUT", body: blob }
            );
            if (!putRes.ok) throw new Error("HTTP " + putRes.status);
            var len = end - start;
            doneBytes += len;
            sentThisRun += len;
            refreshUi();
            break;
          } catch (err) {
            if (attempts >= 3) throw err;
            await new Promise(function (r) { setTimeout(r, 400 * attempts); });
          }
        }
      }
    }

    var workers = [];
    for (var w = 0; w < Math.min(PARALLEL_WORKERS, Math.max(1, queue.length)); w++) {
      workers.push(worker());
    }
    await Promise.all(workers);

    var finRes = await fetch(
      "/api/" + TOKEN + "/upload/" + session.upload_id + "/complete",
      { method: "POST" }
    );
    if (!finRes.ok) throw new Error("Finalize failed: HTTP " + finRes.status);
    var done = await finRes.json();

    var li = document.createElement("li");
    li.className = "file-row";
    li.innerHTML =
      '<div class="file-meta"><div class="file-name"></div><div class="file-sub"></div></div>' +
      '<span class="ok-tag">VERIFIED</span>';
    li.querySelector(".file-name").textContent = done.filename;
    li.querySelector(".file-sub").textContent =
      fmtBytes(done.size) + " • blake3:" + done.blake3.slice(0, 16);
    document.getElementById("uploaded-list").prepend(li);
  }

  function setupReceiveMode() {
    elSubtitle.textContent = "Send files from this device at full Wi-Fi / LAN speed";
    elReceivePanel.hidden = false;
    var input = document.getElementById("file-input");
    var zone = document.getElementById("dropzone");

    async function handleFiles(fileList) {
      for (var i = 0; i < fileList.length; i++) {
        try {
          await uploadSingleFile(fileList[i]);
        } catch (err) {
          alert("Transfer interrupted (" + err.message + "). Re-select the file to resume from the last chunk.");
          break;
        }
      }
    }

    input.addEventListener("change", function (e) {
      if (e.target.files.length) handleFiles(e.target.files);
    });
    zone.addEventListener("dragover", function (e) {
      e.preventDefault();
      zone.classList.add("drag");
    });
    zone.addEventListener("dragleave", function () { zone.classList.remove("drag"); });
    zone.addEventListener("drop", function (e) {
      e.preventDefault();
      zone.classList.remove("drag");
      if (e.dataTransfer.files.length) handleFiles(e.dataTransfer.files);
    });
  }

  fetch("/api/" + TOKEN + "/info")
    .then(function (r) {
      if (!r.ok) throw new Error("HTTP " + r.status);
      return r.json();
    })
    .then(function (info) {
      if (info.mode === "share" && info.manifest) {
        renderShareMode(info.manifest);
      } else {
        setupReceiveMode();
      }
    })
    .catch(function (err) {
      elSubtitle.textContent = "Connection error: " + err.message;
    });
})();
