#!/usr/bin/env python3
"""Independent GNU Linux link/readelf oracle for Cozaic objects."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile
from collections import Counter

fixture = Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
mode = parser.add_mutually_exclusive_group(required=True)
mode.add_argument("--compiler", type=Path)
mode.add_argument("--objects", type=Path)
opts = parser.parse_args()
cc = os.environ.get("CC", "cc")

def run(*argv):
    return subprocess.check_output(argv, text=True, env={**os.environ, "LC_ALL": "C"})

with tempfile.TemporaryDirectory(prefix="cozaic-test-data-") as tmp:
    out = Path(tmp)
    if opts.compiler:
        for name in ("consume", "define"):
            run(opts.compiler.resolve(), "-c", fixture / f"{name}.c", "-o", out / f"{name}.o")
        for invalid in sorted((fixture / "negative").glob("*.c")):
            obj = out / "old.o"
            obj.write_bytes(b"retained")
            proc = subprocess.run([opts.compiler.resolve(), "-c", invalid, "-o", obj], capture_output=True)
            assert proc.returncode and b"error:" in proc.stderr and obj.read_bytes() == b"retained", (invalid, proc)
    else:
        objdir = opts.objects.resolve()
    if opts.compiler:
        objdir = out
    consume, define = [objdir / f"{name}.o" for name in ("consume", "define")]
    reloc = run("readelf", "-rW", consume)
    names = re.findall(r"R_X86_64_GOTPCREL\s+[0-9a-f]+\s+(\w+)\s+-\s+4$", reloc, re.M)
    assert Counter(names) == {"gcc_counter": 2, "gcc_key": 2, "coz_shared": 2, "coz_readonly": 1}, reloc
    sections = run("readelf", "-SW", define)
    symbols = run("readelf", "-sW", define)
    for section, flags, symbol in ((".data", "WA", "coz_shared"), (".rodata", "A", "coz_readonly")):
        line = next(line for line in sections.splitlines() if f" {section} " in line)
        n = re.search(r"\[\s*(\d+)\]", line)[1]
        assert f" {flags} " in line, line
        assert re.search(rf"\b4\s+OBJECT\s+GLOBAL\s+DEFAULT\s+{n}\s+{symbol}$", symbols, re.M), symbols
    oracle = [fixture / "driver.c", fixture / "provider.c"]
    want = "writable and const scalar data ABI: both directions passed\n"
    run(cc, "-std=c17", "-O2", "-pie", *oracle, consume, define, "-o", out / "mixed")
    assert run(out / "mixed") == want
    run(cc, "-shared", consume, define, "-o", out / "libcozdata.so")
    run(cc, "-std=c17", "-O2", *oracle, "-L", out, "-lcozdata", f"-Wl,-rpath,{out}", "-o", out / "dynamic")
    assert run(out / "dynamic") == want
    print(want.strip(), "(PIE and shared library, seven GOTPCREL relocations)")
