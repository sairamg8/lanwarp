(function () {
  var WD = window.LW;

  function init(info) {
    document.getElementById("app-shell").classList.add("wide");
    document.getElementById("mode-subtitle").textContent = info.read_only
      ? "Wi-Fi File Manager (Read-Only)"
      : "Wi-Fi File Manager — Upload, Download, Organize";
    document.getElementById("browse-panel").hidden = false;

    var readOnly = !!info.read_only;
    var roots = info.roots || [];
    var curRoot = roots.length ? roots[0].id : "";
    var curPath = "";
    var showHidden = false;
    var gridMode = false;
    var entries = [];
    var selected = new Set();

    var sidebar = document.getElementById("browse-sidebar");
    var rootsEl = document.getElementById("browse-roots");
    var crumbsEl = document.getElementById("br-crumbs");
    var entriesEl = document.getElementById("br-entries");
    var dropzone = document.getElementById("browse-dropzone");
    var selAll = document.getElementById("br-select-all");
    var dlBtn = document.getElementById("br-download");
    var mkdirBtn = document.getElementById("br-mkdir");
    var renBtn = document.getElementById("br-rename");
    var delBtn = document.getElementById("br-delete");
    var viewBtn = document.getElementById("br-view-toggle");
    var hiddenBtn = document.getElementById("br-hidden-toggle");
    var upBtn = document.getElementById("br-up");
    var upFilesIn = document.getElementById("br-upload-files");
    var upFolderIn = document.getElementById("br-upload-folder");

    if (readOnly) {
      ["br-upload-files-btn", "br-upload-folder-btn", "br-mkdir", "br-rename", "br-delete"].forEach(function (id) {
        document.getElementById(id).hidden = true;
      });
    }

    var uploadUi = {
      card: document.getElementById("br-progress"),
      name: document.getElementById("br-active-name"),
      speed: document.getElementById("br-speed"),
      bar: document.getElementById("br-bar"),
      bytes: document.getElementById("br-bytes"),
      eta: document.getElementById("br-eta")
    };

    function renderRoots() {
      rootsEl.textContent = "";
      roots.forEach(function (r) {
        var btn = document.createElement("button");
        btn.className = "root-btn" + (r.id === curRoot ? " active" : "");
        var lbl = document.createElement("span");
        lbl.className = "root-label";
        lbl.textContent = r.label;
        btn.appendChild(lbl);
        if (r.free_bytes != null && r.total_bytes) {
          var sp = document.createElement("span");
          sp.className = "root-space";
          sp.textContent = "Free " + LW.fmtBytes(r.free_bytes) + " / " + LW.fmtBytes(r.total_bytes);
          var bar = document.createElement("div");
          bar.className = "root-bar";
          var fill = document.createElement("span");
          var used = Math.max(0, Math.min(100, ((r.total_bytes - r.free_bytes) / r.total_bytes) * 100));
          fill.style.width = used.toFixed(1) + "%";
          bar.appendChild(fill);
          btn.append(sp, bar);
        }
        btn.addEventListener("click", function () {
          curRoot = r.id;
          curPath = "";
          sidebar.classList.remove("open");
          loadDir();
        });
        rootsEl.appendChild(btn);
      });
    }

    function updateActionButtons() {
      var n = selected.size;
      dlBtn.disabled = n === 0;
      dlBtn.textContent = n > 0 ? "Download (" + n + ")" : "Download";
      renBtn.disabled = n !== 1;
      delBtn.disabled = n === 0;
    }

    function openFile(entry) {
      var url = "/api/" + LW.TOKEN + "/fs/file?root=" + encodeURIComponent(curRoot) +
        "&path=" + encodeURIComponent(entry.rel_path) + "&inline=1";
      window.open(url, "_blank", "noopener");
    }

    function renderEntries() {
      LW.renderCrumbs(crumbsEl, curPath, function (p) { curPath = p; loadDir(); });
      upBtn.disabled = !curPath;
      entriesEl.className = gridMode ? "entries-grid" : "entries-list";
      entriesEl.textContent = "";
      selAll.checked = false;
      updateActionButtons();

      if (!entries.length) {
        var empty = document.createElement("div");
        empty.className = "empty-row";
        empty.textContent = "Folder is empty.";
        entriesEl.appendChild(empty);
        return;
      }

      entries.forEach(function (e) {
        var chk = document.createElement("input");
        chk.type = "checkbox";
        chk.checked = selected.has(e.rel_path);
        chk.addEventListener("click", function (ev) { ev.stopPropagation(); });
        chk.addEventListener("change", function () {
          if (chk.checked) selected.add(e.rel_path);
          else selected.delete(e.rel_path);
          updateActionButtons();
        });

        var onOpen = function () {
          if (e.is_dir) { curPath = e.rel_path; loadDir(); }
          else { openFile(e); }
        };

        if (gridMode) {
          var tile = document.createElement("div");
          tile.className = "grid-tile";
          var ic = document.createElement("div");
          ic.className = "grid-icon";
          ic.textContent = LW.iconFor(e.name, e.is_dir);
          var nm = document.createElement("div");
          nm.className = "grid-name";
          nm.textContent = e.name;
          var sb = document.createElement("div");
          sb.className = "grid-sub";
          sb.textContent = e.is_dir ? "Folder" : LW.fmtBytes(e.size);
          tile.append(chk, ic, nm, sb);
          tile.addEventListener("click", onOpen);
          entriesEl.appendChild(tile);
        } else {
          var row = document.createElement("div");
          row.className = "file-row";
          var icon = document.createElement("span");
          icon.className = "item-icon";
          icon.textContent = LW.iconFor(e.name, e.is_dir);
          var meta = document.createElement("div");
          meta.className = "file-meta";
          var name = document.createElement("div");
          name.className = "file-name link";
          name.textContent = e.name;
          name.addEventListener("click", onOpen);
          var sub = document.createElement("div");
          sub.className = "file-sub";
          sub.textContent = e.is_dir ? "Folder" : LW.fmtBytes(e.size);
          meta.append(name, sub);

          var dl = document.createElement("button");
          dl.className = "btn btn-sm";
          dl.textContent = e.is_dir ? "ZIP" : "Get";
          dl.addEventListener("click", function (ev) {
            ev.stopPropagation();
            if (e.is_dir) {
              LW.triggerFormDownload("/api/" + LW.TOKEN + "/fs/archive", { root: curRoot, paths: e.rel_path });
            } else {
              window.location.href = "/api/" + LW.TOKEN + "/fs/file?root=" +
                encodeURIComponent(curRoot) + "&path=" + encodeURIComponent(e.rel_path);
            }
          });
          row.append(chk, icon, meta, dl);
          entriesEl.appendChild(row);
        }
      });
    }

    async function loadDir() {
      if (!curRoot) return;
      selected.clear();
      var url = "/api/" + LW.TOKEN + "/fs/list?root=" + encodeURIComponent(curRoot) +
        "&path=" + encodeURIComponent(curPath) + "&hidden=" + (showHidden ? "1" : "0");
      var res = await fetch(url);
      if (!res.ok) {
        alert("Failed to list folder: HTTP " + res.status);
        return;
      }
      var data = await res.json();
      entries = data.entries || [];
      renderRoots();
      renderEntries();
    }

    async function runUpload(items) {
      if (readOnly || !items.length) return;
      try {
        await window.LWUpload.uploadBatch(items, {
          initUrl: "/api/" + LW.TOKEN + "/fs/upload/init",
          extraBody: { root: curRoot, dir: curPath },
          ui: uploadUi
        });
        uploadUi.name.textContent = "Upload complete";
        loadDir();
      } catch (err) {
        alert("Upload interrupted: " + err.message);
      }
    }

    document.getElementById("br-roots-toggle").addEventListener("click", function () {
      sidebar.classList.toggle("open");
    });
    upBtn.addEventListener("click", function () {
      var parts = curPath.split("/").filter(Boolean);
      parts.pop();
      curPath = parts.join("/");
      loadDir();
    });
    document.getElementById("br-refresh").addEventListener("click", loadDir);
    viewBtn.addEventListener("click", function () {
      gridMode = !gridMode;
      viewBtn.textContent = gridMode ? "List" : "Grid";
      renderEntries();
    });
    hiddenBtn.addEventListener("click", function () {
      showHidden = !showHidden;
      hiddenBtn.textContent = showHidden ? "Hide ." : "Hidden";
      loadDir();
    });
    selAll.addEventListener("change", function () {
      selected.clear();
      if (selAll.checked) entries.forEach(function (e) { selected.add(e.rel_path); });
      renderEntries();
    });
    dlBtn.addEventListener("click", function () {
      if (!selected.size) return;
      var arr = Array.from(selected);
      if (arr.length === 1) {
        var found = entries.find(function (e) { return e.rel_path === arr[0]; });
        if (found && !found.is_dir) {
          window.location.href = "/api/" + LW.TOKEN + "/fs/file?root=" +
            encodeURIComponent(curRoot) + "&path=" + encodeURIComponent(found.rel_path);
          return;
        }
      }
      LW.triggerFormDownload("/api/" + LW.TOKEN + "/fs/archive", { root: curRoot, paths: arr.join("\n") });
    });
    mkdirBtn.addEventListener("click", async function () {
      var name = prompt("New folder name:");
      if (!name || !name.trim()) return;
      var res = await fetch("/api/" + LW.TOKEN + "/fs/mkdir", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ root: curRoot, path: curPath, name: name.trim() })
      });
      if (!res.ok) alert("Create folder failed: HTTP " + res.status);
      else loadDir();
    });
    renBtn.addEventListener("click", async function () {
      if (selected.size !== 1) return;
      var target = Array.from(selected)[0];
      var curName = target.split("/").pop();
      var next = prompt("Rename to:", curName);
      if (!next || !next.trim() || next.trim() === curName) return;
      var res = await fetch("/api/" + LW.TOKEN + "/fs/rename", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ root: curRoot, path: target, new_name: next.trim() })
      });
      if (!res.ok) alert("Rename failed: HTTP " + res.status);
      else loadDir();
    });
    delBtn.addEventListener("click", async function () {
      if (!selected.size) return;
      if (!confirm("Delete " + selected.size + " selected item(s)?")) return;
      var res = await fetch("/api/" + LW.TOKEN + "/fs/delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ root: curRoot, paths: Array.from(selected) })
      });
      if (!res.ok) alert("Delete failed: HTTP " + res.status);
      else loadDir();
    });
    upFilesIn.addEventListener("change", function (e) { runUpload(window.LWUpload.fromFileList(e.target.files)); upFilesIn.value = ""; });
    upFolderIn.addEventListener("change", function (e) { runUpload(window.LWUpload.fromFileList(e.target.files)); upFolderIn.value = ""; });
    dropzone.addEventListener("dragover", function (e) { if (!readOnly) { e.preventDefault(); dropzone.classList.add("drag"); } });
    dropzone.addEventListener("dragleave", function () { dropzone.classList.remove("drag"); });
    dropzone.addEventListener("drop", async function (e) {
      if (readOnly) return;
      e.preventDefault();
      dropzone.classList.remove("drag");
      runUpload(await window.LWUpload.collectDroppedItems(e.dataTransfer));
    });

    loadDir();
  }

  window.LWBrowse = { init: init };
})();
