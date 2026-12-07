#!/bin/sh
# Check the exact published compiler binary against independent software
# engines and the emitted Hardcaml circuit. Offline, no generated RTL checked in.
set -eu
if [ "$#" -ne 1 ]; then echo "usage: $0 pinned-cozaic.wasm" >&2; exit 2; fi
wasm=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
root=$(pwd)
build=$(mktemp -d "${TMPDIR:-/tmp}/ricebox-cozaic.XXXXXXXX")
trap 'rm -rf "$build"' EXIT
(cd proof && lean -DwarningAsError=true -q Window.lean &&
 lean -DwarningAsError=true -q ../../proof/FrameInit.lean &&
 lean -DwarningAsError=true -q ../../proof/CopyWindow.lean)
node profile-reference.mjs "$wasm" witness.c > "$build/wasm-reference.json"
python3 -B image.py "$wasm" witness.c "$build/image"
# The simulator receives only the instruction, metadata and initial data ROMs.
dune build --root "$root" --build-dir "$build/build" ./rtl/emit.exe
"$build/build/default/rtl/emit.exe" > "$build/core.v"
iverilog -g2012 -s cozaic_sim -o "$build/core.vvp" "$build/core.v" sim/cozaic.sv
vvp "$build/core.vvp" "+image=$build/image" "+out=$build"
# Reference PC trace and software-computed ELF never enter the simulator.
python3 -B model.py "$wasm" witness.c "$build/model" > "$build/model.log"
python3 -B ../trace_projection.py "$wasm" "$build/image/elided-copies.hex" \
  "$build/model/pc.hex" "$build/rtl-pc.hex"
cmp "$build/rtl-witness.o" "$build/model/witness.o"
python3 -B - "$build" <<'PY'
from hashlib import sha256
from pathlib import Path
import json
import sys

d = Path(sys.argv[1])
ref = json.loads((d / "wasm-reference.json").read_text())
object_hash = sha256((d / "rtl-witness.o").read_bytes()).hexdigest()
mem_hash = sha256((d / "rtl-full.bin").read_bytes()).hexdigest()
pc_hash = sha256((d / "rtl-pc.hex").read_bytes()).hexdigest()
assert object_hash == ref["pin"]["object"]
assert mem_hash == ref["unchanged_final_memory"]
print(f"ELF       {object_hash}")
print(f"76 pages  {mem_hash}")
print(f"PC trace  {pc_hash}")
PY
"${CC:-cc}" "$build/rtl-witness.o" -o "$build/native-witness"
rc=0
"$build/native-witness" || rc=$?
[ "$rc" -eq 37 ]
printf 'Reference byte/PC agreement; independent x86-64 link/run returned %s.\n' "$rc"
