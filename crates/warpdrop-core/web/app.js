(function () {
  var TOKEN = window.WARPDROP_TOKEN;

  function fmtBytes(bytes) {
    if (!bytes || bytes < 1024) return Math.round(bytes || 0) + " B";
    var units = ["KB", "MB", "GB", "TB"];
    var val = bytes;
    var u = -1;
    do {
      val /= 1024;
      u++;
    } while (val >= 1024 && u < units.length - 1);
    return val.toFixed(val >= 100 ? 0 : 1) + " " + units[u];
  }

  function triggerFormDownload(url, fields) {
    var form = document.createElement("form");
    form.method = "POST";
    form.action = url;
    form.style.display = "none";
    Object.keys(fields).forEach(function (k) {
      var input = document.createElement("input");
      input.type = "hidden";
      input.name = k;
      input.value = fields[k];
      form.appendChild(input);
    });
    document.body.appendChild(form);
    form.submit();
    form.remove();
  }

  function iconFor(name, isDir) {
    if (isDir) return "\uD83D\uDCC1";
    var ext = (name.split(".").pop() || "").toLowerCase();
    if (/^(mp4|mkv|webm|mov|avi|m4v)$/.test(ext)) return "\uD83C\uDFAC";
    if (/^(mp3|wav|flac|m4a|aac|ogg)$/.test(ext)) return "\uD83C\uDFB5";
    if (/^(jpg|jpeg|png|gif|webp|svg|bmp)$/.test(ext)) return "\uD83D\uDDBC";
    if (/^(zip|tar|gz|xz|7z|rar|zst)$/.test(ext)) return "\uD83D\uDCE6";
    if (/^(pdf|txt|md|doc|docx|csv|json)$/.test(ext)) return "\uD83D\uDCC4";
    return "\uD83D\uDCC4";
  }

  function renderCrumbs(container, prefix, onNavigate) {
    container.textContent = "";
    var home = document.createElement("button");
    home.className = "crumb";
    home.textContent = "Root";
    home.addEventListener("click", function () { onNavigate(""); });
    container.appendChild(home);
    if (!prefix) return;
    var parts = prefix.split("/").filter(Boolean);
    var acc = "";
    parts.forEach(function (seg) {
      acc = acc ? acc + "/" + seg : seg;
      var target = acc;
      var sep = document.createElement("span");
      sep.className = "crumb-sep";
      sep.textContent = "/";
      var btn = document.createElement("button");
      btn.className = "crumb";
      btn.textContent = seg;
      btn.addEventListener("click", function () { onNavigate(target); });
      container.append(sep, btn);
    });
  }

  window.WD = { TOKEN: TOKEN, fmtBytes: fmtBytes, triggerFormDownload: triggerFormDownload, iconFor: iconFor, renderCrumbs: renderCrumbs };

  window.addEventListener("DOMContentLoaded", function () {
    var sub = document.getElementById("mode-subtitle");
    fetch("/api/" + TOKEN + "/info")
      .then(function (r) {
        if (!r.ok) throw new Error("HTTP " + r.status);
        return r.json();
      })
      .then(function (info) {
        if (info.mode === "share" && info.manifest) {
          window.WDShare.init(info.manifest);
        } else if (info.mode === "browse") {
          window.WDBrowse.init(info);
        } else {
          window.WDReceive.init();
        }
      })
      .catch(function (err) {
        sub.textContent = "Connection error: " + err.message;
      });
  });
})();
