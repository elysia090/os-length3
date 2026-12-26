#!/bin/sh
# The prompt in the machine: the same Rust prompt that stands at a terminal's other end on Linux, in front of a
# terminal the guest's kernel makes, by its own check of it (../../terminal/test/attach.c).
#
#   sh ricebox/distribution/verification/guest/terminal.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
distribution=$(cd "$here/../.." && pwd)
prompt=$distribution/terminal
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
RUSTFLAGS="-C target-feature=+crt-static" \
  cargo build -q --locked --release --target x86_64-unknown-linux-musl --manifest-path "$prompt/Cargo.toml" --target-dir "$prompt/target"
cp "$prompt/target/x86_64-unknown-linux-musl/release/prompt" "$root/prompt"
musl-gcc -static -O2 -pthread -Wall -Wextra "$prompt/test/attach.c" -o "$root/attach"
if node "$distribution/deployment/run.ts" --root "$root" /attach /prompt < /dev/null; then echo "ok   the prompt in the machine"
else echo "FAIL the prompt in the machine"; exit 1; fi
