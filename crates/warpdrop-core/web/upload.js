(function () {
  var WD = window.WD;
  var PARALLEL_WORKERS = 4;

  async function collectDroppedItems(dataTransfer) {
    var out = [];
    var items = dataTransfer.items;
    if (items && items.length && items[0].webkitGetAsEntry) {
      async function walk(entry, prefix) {
        if (entry.isFile) {
          var file = await new Promise(function (res, rej) { entry.file(res, rej); });
          out.push({ file: file, relPath: prefix ? prefix + "/" + file.name : file.name });
        } else if (entry.isDirectory) {
          var reader = entry.createReader();
          var nextPrefix = prefix ? prefix + "/" + entry.name : entry.name;
          while (true) {
            var batch = await new Promise(function (res, rej) { reader.readEntries(res, rej); });
            if (!batch.length) break;
            for (var i = 0; i < batch.length; i++) {
              await walk(batch[i], nextPrefix);
            }
          }
        }
      }
      var entries = [];
      for (var i = 0; i < items.length; i++) {
        var entry = items[i].webkitGetAsEntry();
        if (entry) entries.push(entry);
      }
      for (var j = 0; j < entries.length; j++) {
        await walk(entries[j], "");
      }
      return out;
    }
    var files = dataTransfer.files || [];
    for (var k = 0; k < files.length; k++) {
      var f = files[k];
      out.push({ file: f, relPath: f.webkitRelativePath || f.name });
    }
    return out;
  }

  function fromFileList(fileList) {
    var out = [];
    for (var i = 0; i < fileList.length; i++) {
      var f = fileList[i];
      out.push({ file: f, relPath: f.webkitRelativePath || f.name });
    }
    return out;
  }

  async function uploadEntry(entry, opts) {
    var file = entry.file;
    var relPath = entry.relPath || file.name;
    var ui = opts.ui;
    ui.card.hidden = false;
    ui.name.textContent = relPath;

    var initUrl = opts.initUrl || ("/api/" + WD.TOKEN + "/upload/init");
    var body = Object.assign({}, opts.extraBody || {}, {
      filename: relPath,
      size: file.size,
      last_modified: file.lastModified || 0
    });
    var initRes = await fetch(initUrl, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body)
    });
    if (!initRes.ok) throw new Error("Upload init failed: HTTP " + initRes.status);
    var session = await initRes.json();

    var chunkSize = session.chunk_size;
    var queue = session.missing_chunks.slice();
    var alreadyDone = session.total_chunks - queue.length;
    var doneBytes = Math.min(file.size, alreadyDone * chunkSize);
    var sentThisRun = 0;
    var t0 = performance.now();

    function refresh() {
      var pct = file.size === 0 ? 100 : Math.min(100, (doneBytes / file.size) * 100);
      ui.bar.style.width = pct.toFixed(1) + "%";
      ui.bytes.textContent = WD.fmtBytes(doneBytes) + " / " + WD.fmtBytes(file.size);
      var elapsed = Math.max(0.05, (performance.now() - t0) / 1000);
      var bps = sentThisRun / elapsed;
      ui.speed.textContent = WD.fmtBytes(bps) + "/s";
      var rem = Math.max(0, file.size - doneBytes);
      ui.eta.textContent = bps > 0 ? "ETA " + Math.ceil(rem / bps) + "s" : "--";
    }
    refresh();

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
              "/api/" + WD.TOKEN + "/upload/" + session.upload_id + "/chunk/" + idx,
              { method: "PUT", body: blob }
            );
            if (!putRes.ok) throw new Error("HTTP " + putRes.status);
            var len = end - start;
            doneBytes += len;
            sentThisRun += len;
            refresh();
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
      "/api/" + WD.TOKEN + "/upload/" + session.upload_id + "/complete",
      { method: "POST" }
    );
    if (!finRes.ok) throw new Error("Finalize failed: HTTP " + finRes.status);
    var done = await finRes.json();
    if (opts.onDone) opts.onDone(done);
    return done;
  }

  async function uploadBatch(entries, opts) {
    for (var i = 0; i < entries.length; i++) {
      await uploadEntry(entries[i], opts);
    }
  }

  function initReceive() {
    document.getElementById("mode-subtitle").textContent =
      "Send multiple files or nested folders at full Wi-Fi / LAN speed";
    document.getElementById("receive-panel").hidden = false;
    var zone = document.getElementById("dropzone");
    var fileIn = document.getElementById("file-input");
    var folderIn = document.getElementById("folder-input");
    var list = document.getElementById("uploaded-list");
    var ui = {
      card: document.getElementById("progress-card"),
      name: document.getElementById("active-filename"),
      speed: document.getElementById("speed-label"),
      bar: document.getElementById("bar-fill"),
      bytes: document.getElementById("bytes-label"),
      eta: document.getElementById("eta-label")
    };

    async function run(entries) {
      if (!entries.length) return;
      try {
        await uploadBatch(entries, {
          ui: ui,
          onDone: function (done) {
            var li = document.createElement("li");
            li.className = "file-row";
            var icon = document.createElement("span");
            icon.className = "item-icon";
            icon.textContent = WD.iconFor(done.filename, false);
            var meta = document.createElement("div");
            meta.className = "file-meta";
            var name = document.createElement("div");
            name.className = "file-name";
            name.textContent = done.filename;
            var sub = document.createElement("div");
            sub.className = "file-sub";
            sub.textContent = WD.fmtBytes(done.size) + " \u2022 blake3:" + done.blake3.slice(0, 16);
            meta.append(name, sub);
            var tag = document.createElement("span");
            tag.className = "ok-tag";
            tag.textContent = "VERIFIED";
            li.append(icon, meta, tag);
            list.prepend(li);
          }
        });
      } catch (err) {
        alert("Transfer interrupted (" + err.message + "). Re-select the same file/folder to resume.");
      }
    }

    fileIn.addEventListener("change", function (e) { run(fromFileList(e.target.files)); fileIn.value = ""; });
    folderIn.addEventListener("change", function (e) { run(fromFileList(e.target.files)); folderIn.value = ""; });
    zone.addEventListener("dragover", function (e) { e.preventDefault(); zone.classList.add("drag"); });
    zone.addEventListener("dragleave", function () { zone.classList.remove("drag"); });
    zone.addEventListener("drop", async function (e) {
      e.preventDefault();
      zone.classList.remove("drag");
      run(await collectDroppedItems(e.dataTransfer));
    });
  }

  window.WDUpload = { uploadBatch: uploadBatch, collectDroppedItems: collectDroppedItems, fromFileList: fromFileList };
  window.WDReceive = { init: initReceive };
})();
