#!/usr/bin/env python3
"""Emit a self-contained test shell script for an existing Ricebox prompt.

The objects must already have been produced by the compiler/test under test.
GCC and the linker below are independent, downstream execution oracles.
"""
import base64
from argparse import ArgumentParser
from pathlib import Path
from elfcheck import inspect

parser = ArgumentParser()
parser.add_argument("--objects", type=Path, required=True)
args = parser.parse_args()
fixture = Path(__file__).resolve().parent / "fixture"
for name in ("core", "peer"):
    inspect(args.objects / f"{name}.o", name)

print("""#!/bin/sh
set -eu
export LC_ALL=C SOURCE_DATE_EPOCH=1700000000
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
""")
for name in ("core.o", "peer.o", "driver.c", "abi.c", "align.S"):
    folder = args.objects if name.endswith(".o") else fixture
    data = base64.b64encode((folder / name).read_bytes()).decode()
    print(f"printf %s '{data}' | base64 -d > {name}")
print("""gcc -std=c17 -O2 -static -Wl,--build-id=none driver.c abi.c align.S core.o peer.o -o mixed
readelf -h mixed | grep -E 'Type:|Machine:'
sha256sum core.o peer.o mixed
./mixed""")
