"""Apply the selected tag to the ephemeral build checkout only."""
import os
import re
from pathlib import Path

tag = os.environ["RELEASE_TAG"]
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
    raise ValueError("Invalid release tag")
version = tag[1:]


def update(file, pattern, count):
    path = Path(file)
    text, replacements = re.subn(pattern, lambda m: m[1] + version + '"', path.read_text())
    if replacements != count:
        raise ValueError(f"Unexpected version fields in {file}")
    path.write_text(text)


update("Cargo.toml", r'(?m)^(version = ")[0-9.]+"', 1)
update("Cargo.lock", r'(?m)^(name = "lanwarp-(?:cli|core|app)"\nversion = ")[0-9.]+"', 3)
update("apps/lanwarp-app/src-tauri/tauri.conf.json", r'("version": ")[0-9.]+"', 1)
