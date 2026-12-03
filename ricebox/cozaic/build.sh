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
if [ -n "${WASI_SDK:-}" ]; then
    clang=${WASM_CLANG:-$WASI_SDK/bin/clang}
    wasm_ld=${WASM_LD:-$WASI_SDK/bin/wasm-ld}
else
    clang=${WASM_CLANG:-clang}
    wasm_ld=${WASM_LD:-wasm-ld}
fi
"$cc" -std=c11 -O2 -Wall -Wextra -Werror -c "$base/src/compiler.c" -o "$temp/native.o"
"$cc" -std=c11 -O2 -Wall -Wextra -Werror "$base/src/cli.c" "$base/src/preprocess.c" "$base/src/condition.c" "$base/src/macro.c" "$temp/native.o" -o "$temp/cozaic"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/compiler.c" -o "$temp/wasm.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/preprocess.c" -o "$temp/preprocess.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/condition.c" -o "$temp/condition.o"
"$clang" --target=wasm32-unknown-unknown -std=c11 -O2 -ffreestanding \
    -nostdlib -fno-builtin -Wall -Wextra -Werror -c "$base/src/macro.c" -o "$temp/macro.o"
"$wasm_ld" --no-entry --export-memory -z stack-size=262144 \
    --export=compiler_input --export=compiler_output --export=compiler_error \
    --export=compiler_error_at --export=compiler_run \
    --export=pp_root --export=pp_begin --export=pp_needed --export=pp_dst \
    --export=pp_limit --export=pp_feed --export=pp_set_user_include --export=pp_set_sysroot --export=pp_set_target --export=pp_miss --export=pp_size --export=pp_deps \
    --export=pp_dep --export=pp_error --export=pp_locate --export=pp_file \
    --export=pp_line --export=pp_col "$temp/wasm.o" "$temp/preprocess.o" "$temp/condition.o" "$temp/macro.o" -o "$temp/cozaic.wasm"
cp "$temp/cozaic" "$temp/cozaic.wasm" "$out/"
