#!/bin/sh
# Reconstruct the C modules used by the paired 0.1.0 Linux capsule.
set -eu
[ "$#" = 3 ] || { echo "Usage: $0 HISTORY_CHECKOUT SDK34_CLANG FRESH_OUT" >&2; exit 2; }
historical=./$1
case "$1" in /*) historical=$1;; esac
compiler=$2
case "$compiler" in /*) :;; *) compiler=$(pwd -P)/$compiler;; esac
[ "$(git -C "$historical" rev-parse HEAD)" = c701498d69e49bb67b490b8c8fe2d2eef00d0718 ]
git -C "$historical" diff --quiet HEAD --
zydis=$historical/src/v2/x86/third_party/zydis
[ "$(git -C "$zydis" rev-parse HEAD)" = a2278f1d254e492f6a6b39f6cb5d1f5d515659dc ]
[ "$(git -C "$zydis/dependencies/zycore" rev-parse HEAD)" = 0b2432ced0884fd152b471d97ecf0258ff4d859f ]
mkdir -- "$3"
out=$(cd "$3" && pwd -P)
make -B -C "$historical/src/v2/vm" wasm WASM_CC="$compiler" WASM_OUTPUT="$out/vm.object" WASM_PROFILE=0
# The VM owns 1,122,304 bytes. Its diagnostic emitter default of 128 KiB
# would overlap it. This is the archived pair's 2 MiB placement.
make -B -C "$historical/src/v2/wasm-compiler" wasm WASM_CC="$compiler" \
    WASM_OUTPUT="$out/compiler.object" COLD_STATIC_MIN=2097152
cd "$out"
printf '%s\n' \
    '4a14da3a861d5b877a77db9334e2db20baf19eb06b5d43310e75e16703a9dccc  vm.object' \
    '263e444dc64d0cd93a52a9413e1046e9379ae5ad8a7900c87129b8289849e565  compiler.object' | sha256sum -c -
