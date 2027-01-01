#!/usr/bin/env bash
set -euo pipefail
bash .github/verify-ci.sh
cd assets
for extension in rpm deb AppImage dmg msi exe apk zip; do
  test -s "$(find . -maxdepth 1 -name "*.$extension" -print -quit)"
done
test -s "lanwarp-$TAG-aarch64-apple-darwin.tar.gz"
test -s "lanwarp-$TAG-x86_64-unknown-linux-gnu.tar.gz"
for file in *; do
  [[ $file == *.sha256 ]] || test -s "$file.sha256"
done
sha256sum -c -- *.sha256
gh release create "$TAG" --target "$GITHUB_SHA" --generate-notes --title "LanWarp ${TAG#v}" --draft ./*
test "$(gh api "repos/$GITHUB_REPOSITORY/commits/main" --jq .sha)" = "$GITHUB_SHA"
gh release edit "$TAG" --draft=false --latest
