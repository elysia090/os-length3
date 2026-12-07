#!/bin/sh
# Run with Lean, Hardcaml/Dune, Node and Icarus on PATH. No network needed.
set -eu
cd "$(dirname "$0")"
root=$(pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/ricebox-wasmcpu.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
(
  cd proof
  mkdir "$work/proofs"
  lean -DwarningAsError=true -o "$work/proofs/Schedule.olean" Schedule.lean
  LEAN_PATH="$work/proofs" lean -DwarningAsError=true Region.lean
)
node --test test/*.test.mjs
node test/region-vectors.mjs "$work/vectors"
dune build --root "$root" --build-dir "$work/build" ./rtl/emit.exe
"$work/build/default/rtl/emit.exe" > "$work/region.v"
iverilog -g2012 -s compare -o "$work/compare.vvp" "$work/region.v" sim/compare.sv
n=0
while IFS= read -r id || [ -n "$id" ]; do
  printf '%s: ' "$id"
  vvp "$work/compare.vvp" "+case=$work/vectors/$id"
  n=$((n + 1))
done < "$work/vectors/cases.txt"
[ "$n" -gt 0 ]
printf 'RTL / standard Wasm engine: %s batch cases checked.\n' "$n"
