(function () {
  const api = window.WarpDropAPI;
  const app = window.WarpDropApp;
  const $ = (id) => document.getElementById(id);

  let customRoots = null;

  function renderRootsChips(roots) {
    const box = $("browse-roots-preview");
    box.textContent = "";
    (roots || []).forEach((r) => {
      const chip = document.createElement("span");
      chip.className = "root-chip";
      const free = r.free_bytes != null ? ` (${app.formatBytes(r.free_bytes)} free)` : "";
      chip.textContent = `${r.label}${free}`;
      box.appendChild(chip);
    });
  }

  async function refreshRoots() {
    if (customRoots) {
      renderRootsChips(customRoots);
      return;
    }
    try {
      const roots = await api.listDefaultRoots();
      renderRootsChips(roots);
    } catch (_) {
      renderRootsChips([]);
    }
  }

  async function startBrowse() {
    app.showNotice("");
    const readOnly = $("browse-readonly").checked;
    try {
      const info = await api.startBrowse(customRoots, readOnly);
      app.renderQr("browse-qr", info.qr_svg);
      $("browse-url").value = info.urls[0] || "";
      $("browse-result").hidden = false;
      $("share-result").hidden = true;
      $("receive-result").hidden = true;
      renderRootsChips(info.roots);
      app.setStatus(readOnly ? "Browsing (RO)" : "File Manager", true);
    } catch (err) {
      app.showNotice(String(err), "error");
    }
  }

  $("btn-start-browse").addEventListener("click", startBrowse);
  window.WarpDropBrowseTab = {
    refreshRoots,
    setCustomRoots(roots) {
      customRoots = roots && roots.length ? roots : null;
      renderRootsChips(customRoots || []);
    },
  };
})();
