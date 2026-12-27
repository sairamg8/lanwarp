(function () {
  var WD = window.LW;

  function init(manifest) {
    document.getElementById("mode-subtitle").textContent =
      "Browse folders, select multiple items for ZIP, or download single files";
    document.getElementById("share-panel").hidden = false;
    document.getElementById("share-root-name").textContent = manifest.root_name;
    document.getElementById("share-summary").textContent =
      manifest.files.length + " file(s) \u2022 " + LW.fmtBytes(manifest.total_bytes);

    var curPrefix = "";
    var selectedFiles = new Set();
    var selectedFolders = new Set();

    var listEl = document.getElementById("share-entries");
    var crumbsEl = document.getElementById("share-crumbs");
    var upBtn = document.getElementById("share-up");
    var dlAllBtn = document.getElementById("share-dl-all");
    var dlSelBtn = document.getElementById("share-dl-selected");
    var selAllChk = document.getElementById("share-select-all");

    function filesUnder(folderPath) {
      var pfx = folderPath + "/";
      var out = [];
      manifest.files.forEach(function (f, idx) {
        if (f.rel_path.indexOf(pfx) === 0) out.push(idx);
      });
      return out;
    }

    function updateSelButton() {
      var indices = new Set(selectedFiles);
      selectedFolders.forEach(function (dir) {
        filesUnder(dir).forEach(function (idx) { indices.add(idx); });
      });
      dlSelBtn.hidden = indices.size === 0;
      dlSelBtn.textContent = "Download Selected (" + indices.size + ")";
    }

    function visibleItems() {
      var folders = new Map();
      var files = [];
      var pfx = curPrefix ? curPrefix + "/" : "";
      manifest.files.forEach(function (f, idx) {
        if (pfx && f.rel_path.indexOf(pfx) !== 0) return;
        var rest = pfx ? f.rel_path.slice(pfx.length) : f.rel_path;
        var slash = rest.indexOf("/");
        if (slash === -1) {
          files.push({ idx: idx, name: rest, file: f });
        } else {
          var dirName = rest.slice(0, slash);
          var dirPath = pfx + dirName;
          var info = folders.get(dirName) || { name: dirName, path: dirPath, count: 0, size: 0 };
          info.count += 1;
          info.size += f.size;
          folders.set(dirName, info);
        }
      });
      var folderArr = Array.from(folders.values()).sort(function (a, b) {
        return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
      });
      files.sort(function (a, b) {
        return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
      });
      return { folders: folderArr, files: files };
    }

    function render() {
      LW.renderCrumbs(crumbsEl, curPrefix, function (p) { curPrefix = p; render(); });
      upBtn.hidden = !curPrefix;
      listEl.textContent = "";
      selAllChk.checked = false;

      var items = visibleItems();
      items.folders.forEach(function (dir) {
        var li = document.createElement("li");
        li.className = "file-row";
        var chk = document.createElement("input");
        chk.type = "checkbox";
        chk.checked = selectedFolders.has(dir.path);
        chk.addEventListener("change", function () {
          if (chk.checked) selectedFolders.add(dir.path);
          else selectedFolders.delete(dir.path);
          updateSelButton();
        });
        var icon = document.createElement("span");
        icon.className = "item-icon";
        icon.textContent = LW.iconFor(dir.name, true);
        var meta = document.createElement("div");
        meta.className = "file-meta";
        var name = document.createElement("div");
        name.className = "file-name link";
        name.textContent = dir.name;
        name.addEventListener("click", function () { curPrefix = dir.path; render(); });
        var sub = document.createElement("div");
        sub.className = "file-sub";
        sub.textContent = dir.count + " file(s) \u2022 " + LW.fmtBytes(dir.size);
        meta.append(name, sub);

        var zipBtn = document.createElement("button");
        zipBtn.className = "btn btn-sm btn-primary";
        zipBtn.textContent = "Download ZIP";
        zipBtn.addEventListener("click", function () {
          LW.triggerFormDownload("/api/" + LW.TOKEN + "/archive", { prefix: dir.path });
        });
        li.append(chk, icon, meta, zipBtn);
        listEl.appendChild(li);
      });

      items.files.forEach(function (item) {
        var li = document.createElement("li");
        li.className = "file-row";
        var chk = document.createElement("input");
        chk.type = "checkbox";
        chk.checked = selectedFiles.has(item.idx);
        chk.addEventListener("change", function () {
          if (chk.checked) selectedFiles.add(item.idx);
          else selectedFiles.delete(item.idx);
          updateSelButton();
        });
        var icon = document.createElement("span");
        icon.className = "item-icon";
        icon.textContent = LW.iconFor(item.name, false);
        var meta = document.createElement("div");
        meta.className = "file-meta";
        var name = document.createElement("div");
        name.className = "file-name";
        name.textContent = item.name;
        var sub = document.createElement("div");
        sub.className = "file-sub";
        sub.textContent = LW.fmtBytes(item.file.size) + " \u2022 blake3:" + item.file.file_hash.slice(0, 12);
        meta.append(name, sub);

        var dl = document.createElement("a");
        dl.className = "btn btn-sm btn-primary";
        dl.textContent = "Download";
        dl.download = item.name;
        dl.href = "/api/" + LW.TOKEN + "/file/" + item.idx;
        li.append(chk, icon, meta, dl);
        listEl.appendChild(li);
      });

      updateSelButton();
    }

    upBtn.addEventListener("click", function () {
      var parts = curPrefix.split("/").filter(Boolean);
      parts.pop();
      curPrefix = parts.join("/");
      render();
    });

    dlAllBtn.addEventListener("click", function () {
      LW.triggerFormDownload("/api/" + LW.TOKEN + "/archive", {});
    });

    dlSelBtn.addEventListener("click", function () {
      var indices = new Set(selectedFiles);
      selectedFolders.forEach(function (dir) {
        filesUnder(dir).forEach(function (idx) { indices.add(idx); });
      });
      if (!indices.size) return;
      LW.triggerFormDownload("/api/" + LW.TOKEN + "/archive", {
        indices: Array.from(indices).join(",")
      });
    });

    selAllChk.addEventListener("change", function () {
      var items = visibleItems();
      items.folders.forEach(function (d) {
        if (selAllChk.checked) selectedFolders.add(d.path);
        else selectedFolders.delete(d.path);
      });
      items.files.forEach(function (f) {
        if (selAllChk.checked) selectedFiles.add(f.idx);
        else selectedFiles.delete(f.idx);
      });
      render();
    });

    render();
  }

  window.LWShare = { init: init };
})();
