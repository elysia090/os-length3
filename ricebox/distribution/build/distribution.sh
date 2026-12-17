#!/bin/sh
# The root as layers (a web root: its index, packs and blobs, as a page reads it), made from a release root: the
# current translator Wasm built from this tree, then
# build/distribution.ts; and the box's maker put beside it (build/muk-artifact.ts).
#
#   sh ricebox/distribution/build/distribution.sh ROOT.tar.zst OUT
#
# The default still requests a whole-program deployment; supply its genuine --sods tool.
# --source-only instead preserves originals for an explicitly selected source consumer.
# Set WASM_CC to the pinned WASI SDK clang. Muk is built by its own C toolchain.
set -eu
[ "$#" -ge 2 ] || { echo "usage: sh ricebox/distribution/build/distribution.sh ROOT.tar.zst OUT" >&2; exit 2; }
build=$(cd "$(dirname "$0")" && pwd -P)
here=$(cd "$build/../../.." && pwd)
sods=$(cd "$here/ricebox/sods" && pwd)
root=$1
out=$2
shift 2
mode=default
for arg; do case "$arg" in --hot|--deploy|--source-only) mode=explicit ;; esac; done
if [ "$mode" = default ]; then set -- --deploy "$@"; fi
target=${SODS_BUILD:-$here/target/sods}
case "$target" in /*) ;; *) target="$PWD/$target" ;; esac
make -C "$sods" BUILD="$target" compiler

# Compose both pieces privately. The publisher keeps recoverable old files in
# a sibling directory, outside the disposable workspace and published tree.
parent=${RICEBOX_STAGE_PARENT:-$(dirname "$out")}
mkdir -p "$parent"
work=$(mktemp -d "$parent/.ricebox-webroot.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
node "$build/distribution.ts" "$root" "$work/next" --translator "$target/sods.wasm" "$@"
if [ ! -f "$work/next/muk.json" ]; then node "$build/muk-artifact.ts" "$work/next"; fi
node "$build/publish-tree.ts" "$work/next" "$out" "$parent"
printf 'Web root is in %s\n' "$out"
