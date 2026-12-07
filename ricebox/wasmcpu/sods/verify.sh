#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then echo "usage: $0 pinned-sods.wasm" >&2; exit 2; fi
wasm=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
root=$(pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/ricebox-sods.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

(cd proof && lean -DwarningAsError=true -q Boundaries.lean &&
 lean -DwarningAsError=true -q ../../proof/FrameInit.lean &&
 lean -DwarningAsError=true -q ../../proof/CopyWindow.lean)
python3 -B - "$wasm" "$work" <<'PY'
from hashlib import sha256
from pathlib import Path
import sys
wasm,work=map(Path,sys.argv[1:3])
assert sha256(wasm.read_bytes()).hexdigest()=="fb0209df4ab379d143fe25c29ef1c46700d7aaa6e4603ad9345ea989cc7b01f4"
elf=bytes.fromhex(Path("exit-37.hex").read_text())
assert len(elf)==592 and sha256(elf).hexdigest()=="fdfb706312c0925bcb697e744c2425a72b1efd77dcfca53206c90736bf1ddafa"
(work/"exit.elf").write_bytes(elf)
PY

# The DUT gets only immutable code/table/initial memory and the original ELF.
# Both reference executions are run separately, AFTER the RTL simulation.
python3 -B image_sods.py "$wasm" "$work/exit.elf" "$work/image"
dune build --root "$root" --build-dir "$work/build" ./rtl/emit.exe
"$work/build/default/rtl/emit.exe" > "$work/core.v"
verilator --cc --exe --build -j "${JOBS:-2}" -Wno-fatal --top-module wasmcpu_sods \
  --Mdir "$work/obj" -CFLAGS '-std=c++20 -O3' "$work/core.v" "$root/sim/sods.cc" > "$work/build.log" 2>&1 \
  || { cat "$work/build.log" >&2; exit 1; }
"$work/obj/Vwasmcpu_sods" "$work/image" "$work"

node translate.mjs "$wasm" "$work/exit.elf" "$work/reference.wasm" > "$work/reference.json"
python3 -B model_sods.py "$wasm" "$work/exit.elf" "$work/model.wasm" \
  --trace "$work/model-pc.hex" > "$work/model.json"
python3 -B ../trace_projection.py "$wasm" "$work/image/elided-copies.hex" \
  "$work/model-pc.hex" "$work/rtl-pc.hex"
cmp "$work/rtl-output.wasm" "$work/reference.wasm"
cmp "$work/rtl-output.wasm" "$work/model.wasm"
python3 -B - "$work" <<'PY'
from hashlib import sha256
from pathlib import Path
import json,sys

w=Path(sys.argv[1])
ref=json.loads((w/"reference.json").read_text())
model=json.loads((w/"model.json").read_text())
assert ref["translatedBytes"]==3280 and ref["memory_pages"]=={"initial":22,"final":29}
assert ref["translation"]=="bc927b42e203c565f489e129e1058998634a24980b9003bcd84c4359b6e297ed"
assert ref["state_sha"]=="a9a97de5c4c2f8bed7782c9620e8406a16af8c0c01948c61aba254b2c4eea242"
assert model["wasm"]==ref["translation"] and model["memory"]==ref["state_sha"]
rtl=w/"rtl-memory.bin"
assert rtl.stat().st_size==29*65536
assert sha256(rtl.read_bytes()).hexdigest()==ref["state_sha"]
print("artifact SHA256",ref["translation"])
print("29-page state SHA256",ref["state_sha"])
print("Unmodified Sods translator: RTL, exact software model, and standard engine agree.")
PY
