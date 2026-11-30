#!/usr/bin/env bash
# Optional: rebuild compact baseline from the previously prepared-module-handoff proof directory.
set -euo pipefail
H="$(realpath "${1:?handoff directory}")"; OUT="$(realpath -- "${2:?new empty output directory}")"; HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p -- "$OUT"; cd -- "$OUT"
test -z "$(ls -A .)" || { echo 'Must be an empty directory' >&2; exit 1; }
cp "$H"/{page.js,index.html,pins.js,bulk-unshared.wasm,worker.js} .
patch --fuzz=0 --silent worker.js < "$HERE/worker.patch"
python3 "$HERE/directify.py" "$H/assets" "$OUT/assets"
python3 "$HERE/fold-capacity.py" "$OUT" --dense > metadata.json
echo '36eaedfd3ebb63ba0d8ca856bfe588b7330e484c3f31cbba14c87c5aaf637253  worker.js' | sha256sum --check -
echo 'bc45617949acc2a30e862383976292a1f23ecd309a9b17aa7350f719886989ec  assets/peer.fragments.json' | sha256sum --check -
