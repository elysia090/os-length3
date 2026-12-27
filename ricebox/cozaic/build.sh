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

# One list of translation units serves both hosts. The native build adds
# the command line; the module exports the raw interface instead.
core=$(cd "$base" && ls src/compiler/*.c src/compiler/*/*.c src/preprocess/*.c)
strict="-std=c11 -O2 -Wall -Wextra -Werror"

# compile DIRECTORY COMMAND...: build each unit, reporting the first failure.
compile() {
    objects="$temp/$1"
    shift
    mkdir -p "$objects"
    pids=
    for source in $sources; do
        "$@" $strict -c "$base/$source" -o "$objects/$(echo "$source" | tr / _).o" &
        pids="$pids $!"
    done
    failed=0
    for pid in $pids; do wait "$pid" || failed=1; done
    return "$failed"
}

sources="$core src/driver/native/cli.c"
compile native "${CC:-cc}" -DCOZAIC_WIDE_HOST="$wide" -DCOZAIC_LARGE_HOST="$large"
"${CC:-cc}" "$temp"/native/*.o -o "$temp/cozaic"
(cd "$base" && "$temp/cozaic" --target=x86_64-linux-musl -c runtime/atomic-objects.c -o "$temp/cozaic-atomics.o")
chmod 644 "$temp/cozaic-atomics.o"

sources=$core
compile wasm "$clang" --target=wasm32-unknown-unknown -ffreestanding -nostdlib -fno-builtin
exports=
for name in compiler_input compiler_output compiler_error compiler_error_at compiler_run \
    compiler_run_hosted compiler_set_tls_model pp_root pp_begin pp_begin_hosted pp_needed pp_dst \
    pp_limit pp_feed pp_set_user_include pp_set_sysroot pp_set_target pp_miss pp_size pp_deps \
    pp_dep pp_error pp_locate pp_file pp_line pp_col; do
    exports="$exports --export=$name"
done
"$wasm_ld" --no-entry --export-memory -z stack-size=1048576 $exports \
    "$temp"/wasm/*.o -o "$temp/cozaic.wasm"
cp "$temp/cozaic" "$temp/cozaic.wasm" "$temp/cozaic-atomics.o" "$out/"
