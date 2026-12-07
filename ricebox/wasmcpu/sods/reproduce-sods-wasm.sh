#!/bin/sh
# Build the exact Sods module from source; pass a clone which contains the pin
# and the desired output filename. Use Rust 1.100.0, including the standard
# library for wasm32-unknown-unknown. No original Wasm or output oracle is read.
set -eu
test "$#" -eq 2 || { echo "usage: $0 os-length3-checkout output.wasm" >&2; exit 2; }
repo=$(cd "$1" && pwd -P)
out=$2
case "$out" in /*) ;; *) out="$PWD/$out";; esac
pin=40a1c73fc14f848209c341ccf05f3161507fb9ca
expected=fb0209df4ab379d143fe25c29ef1c46700d7aaa6e4603ad9345ea989cc7b01f4
rustc -vV | grep -qx 'commit-hash: 0ef1bc386059596dada8fb65b50425aab2ea637a'
cargo -V | grep -q '^cargo 1\.100\.0 '
base=$(mktemp -d "${TMPDIR:-/tmp}/sods-rebuild.XXXXXXXX")
base=$(cd "$base" && pwd -P)
mkdir -p "$base/source" "$base/tmp" "${CARGO_HOME:-$HOME/.cargo}"
export TMPDIR="$base/tmp"
CARGO_HOME=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
export CARGO_HOME
git -C "$repo" archive "$pin" .cargo ricebox/sods > "$base/source.tar"
tar xf "$base/source.tar" -C "$base/source"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WORKSPACE_WRAPPER CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS
export CARGO_TARGET_DIR="$base/target" RUSTC_WRAPPER="$base/remap" SODS_SOURCE="$base/source"
# These two strings occur in Rust's DWARF and file!()/panic locations in the
# original object. They do not name directories the reviewer needs to create.
cat > "$RUSTC_WRAPPER" <<'WRAPPER'
#!/bin/sh
prefix=/home/elysia090/Projects/Why/os-length3/.tmp
exec "$@" "--remap-path-prefix=$SODS_SOURCE=$prefix/pr250-fix" "--remap-path-prefix=$CARGO_HOME=$prefix/deps/cargo"
WRAPPER
chmod +x "$RUSTC_WRAPPER"
cd "$base/source/ricebox/sods"
printf '%s  Cargo.lock\n' '8fd3bdd166f2308a285623ed4b0967fea887f36e1ada0d5579dd6a5414e89464' | sha256sum --check
if [ "${SODS_FETCH:-0}" = 1 ]; then
  cargo fetch --locked --target wasm32-unknown-unknown
fi
cargo build --offline --locked --release --target wasm32-unknown-unknown --lib
artifact="$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/sods.wasm"
printf '%s  %s\n' "$expected" "$artifact" | sha256sum --check
cp "$artifact" "$out"
printf '%s  %s\n' "$expected" "$out"
