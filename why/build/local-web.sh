#!/bin/sh
# Assemble a new, offline WHY 0.0.1 web distribution from an independent
# Ricebox release. Does not install, publish, fetch, build a guest, or stage
# an old root. Run on GNU/Linux with its preinstalled locked build tools.
set -eu
[ "$#" -eq 3 ] || { echo "usage: sh why/build/local-web.sh RICEBOX_DIR MANIFEST_SHA256 NEW_OUTPUT_DIR" >&2; exit 2; }
here=$(cd "$(dirname "$0")/../.." && pwd -P)
artifact=$(cd -- "$1" && pwd -P)
parent=$(cd -- "$(dirname -- "$3")" && pwd -P)
result=$parent/$(basename -- "$3")
[ ! -e "$result" ] && [ ! -L "$result" ] || { echo "WHY output already exists: $result" >&2; exit 2; }
case "$parent/" in "$artifact/"*) echo "WHY output must be separate from Ricebox" >&2; exit 2;; esac
version=$(cat "$here/why/VERSION")
stage=$(mktemp -d "$parent/.why-local.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
cd -- "$here"
unset TAURI_ENV_PLATFORM WHY_INDEXED_WEBROOT WHY_INDEXED_WEBROOT_SHA256
# The page may still talk to its own WHY origin; never use the hosted legacy
# guest root as a source. No package-manager or dependency downloads here.
VITE_LENGTH3_REMOTE= CARGO_NET_OFFLINE=true WHY_RICEBOX_ARTIFACT="$artifact" WHY_RICEBOX_MANIFEST_SHA256="$2" \
    node "$here/node_modules/vite/bin/vite.js" build --config why/app/vite.config.ts --outDir "$stage/site"
test -f "$stage/site/ricebox-dependency.json"
test -f "$stage/site/index.html"
test ! -e "$stage/site/webroot/webroot.json"
install -m 755 "$here/why/build/local-web-launch.py" "$stage/why-local"
# Archive the executable and its strictly bounded site, never build tools.
(cd "$stage" && zip -q -r "why-web-$version.zip" why-local site)
(cd "$stage" && sha256sum "why-web-$version.zip" > SHA256SUMS)
# GNU mv -T prevents a concurrently-created destination becoming a parent.
mv -Tn -- "$stage" "$result"
[ ! -e "$stage" ] || { echo "WHY output already exists: $result" >&2; exit 2; }
printf '%s\n' "$result"
