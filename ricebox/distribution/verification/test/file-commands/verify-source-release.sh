#!/bin/sh
# Clean source producer + genuine local consumers. Fetching/installation of
# the pinned build prerequisites happens beforehand, never while the guest runs.
set -eu
[ "$#" -eq 1 ] && [ -f "$1" ] && [ -n "${WASM_CC:-}" ] || {
  echo 'usage: WASM_CC=/path/to/wasi-sdk-34/bin/clang CHROMIUM_PATH=/path/to/chrome sh verify-source-release.sh PINNED-ZSTD.tar.gz' >&2; exit 2;
}
repo=$(cd "$(dirname "$0")/../../../../.." && pwd -P)
source=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
export RICEBOX_ZSTD_SOURCE="$source"
work=$(mktemp -d "${TMPDIR:-/tmp}/file-stage.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT; trap 'exit 143' TERM
cd "$repo"
make -C ricebox/sods WASM_CC="$WASM_CC" BUILD="$work/compiler" package
export SODS_WASM="$work/compiler/sods.wasm" SODS_INSTALLED_CONSUMER="$work/consumer" CARGO_TARGET_DIR="$work/target"
mkdir -p "$SODS_INSTALLED_CONSUMER"
printf '{"private":true,"type":"module"}\n' > "$SODS_INSTALLED_CONSUMER/package.json"
npm_config_cache="$work/npm-cache" npm install --prefix "$SODS_INSTALLED_CONSUMER" --offline --no-audit --no-fund --ignore-scripts "$work/compiler"/sods-*.tgz
sh ricebox/distribution/build/codec/build.sh "$source" "$work/codec-a"
sh ricebox/distribution/build/codec/build.sh "$source" "$work/independent-codec-b"
for name in pack-zstd.wasm zstd.LICENSE wasi-sdk-34.NOTICES source.json; do cmp -- "$work/codec-a/$name" "$work/independent-codec-b/$name"; done
tar -xOf "$source" "zstd-$(node -p 'require(process.argv[1]).version' "$work/codec-a/source.json")/LICENSE" | cmp - "$work/codec-a/zstd.LICENSE"
export RICEBOX_PACK_CODEC="$work/codec-a/pack-zstd.wasm"
sha256sum "$SODS_WASM" "$work/compiler"/sods-*.tgz "$RICEBOX_PACK_CODEC" "$work/codec-a/zstd.LICENSE" "$work/codec-a/wasi-sdk-34.NOTICES"
unshare --user --map-current-user --net --keep-caps sh -ec '
  ip link set lo up
  timeout --kill-after=2s 20s node ricebox/distribution/verification/test/file-commands/pack-integrity.mjs
  exec timeout --kill-after=3s 100s node --test ricebox/distribution/build/test/compiler-code.test.ts ricebox/distribution/build/test/source-root.integration.ts'
