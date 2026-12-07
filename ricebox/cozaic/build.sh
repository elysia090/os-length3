#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: sh ricebox/cozaic/build.sh OUTPUT_DIRECTORY" >&2
    exit 2
fi
mkdir -p "$1"
out=$(cd "$1" && pwd)
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
cc=${CC:-cc}
case "${COZAIC_NATIVE_PROFILE:-compact}" in
    compact) wide=0; large=0 ;;
    wide) wide=1; large=0 ;;
    large) wide=1; large=1 ;;
    *) echo "COZAIC_NATIVE_PROFILE must be compact, wide or large" >&2; exit 2 ;;
esac
if [ -n "${WASI_SDK:-}" ]; then
    clang=${WASM_CLANG:-$WASI_SDK/bin/clang}
    wasm_ld=${WASM_LD:-$WASI_SDK/bin/wasm-ld}
else
    clang=${WASM_CLANG:-clang}
    wasm_ld=${WASM_LD:-wasm-ld}
fi
"$cc" -DCOZAIC_WIDE_HOST="$wide" -DCOZAIC_LARGE_HOST="$large" -std=c11 -O2 -Wall -Wextra -Werror -c "$base/src/compiler/c-to-elf.c" -o "$temp/native.o"
"$cc" -DCOZAIC_WIDE_HOST="$wide" -DCOZAIC_LARGE_HOST="$large" -std=c11 -O2 -Wall -Wextra -Werror "$base/src/driver/native/cli.c" "$base/src/preprocess/preprocess.c" "$base/src/preprocess/condition.c" "$base/src/preprocess/macros.c" "$temp/native.o" -o "$temp/cozaic"
(cd "$base" && "$temp/cozaic" --target=x86_64-linux-musl -c runtime/atomic-objects.c -o "$temp/cozaic-atomics.o")
chmod 644 "$temp/cozaic-atomics.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/compiler/c-to-elf.c" -o "$temp/wasm.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/preprocess/preprocess.c" -o "$temp/preprocess.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/preprocess/condition.c" -o "$temp/pp_condition.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/preprocess/macros.c" -o "$temp/pp_macros.o"
"$wasm_ld" --no-entry --export-memory -z stack-size=262144 \
    --export=compiler_input --export=compiler_output --export=compiler_error \
    --export=compiler_error_at --export=compiler_run --export=compiler_run_hosted --export=compiler_set_tls_model \
    --export=pp_root --export=pp_begin --export=pp_begin_hosted --export=pp_needed --export=pp_dst \
    --export=pp_limit --export=pp_feed --export=pp_set_user_include --export=pp_set_sysroot --export=pp_set_target --export=pp_miss --export=pp_size --export=pp_deps \
    --export=pp_dep --export=pp_error --export=pp_locate --export=pp_file \
    --export=pp_line --export=pp_col "$temp/wasm.o" "$temp/preprocess.o" "$temp/pp_condition.o" "$temp/pp_macros.o" -o "$temp/cozaic.wasm"
cp "$temp/cozaic" "$temp/cozaic.wasm" "$temp/cozaic-atomics.o" "$out/"
