#!/usr/bin/env python3
"""GNU packed layout and reciprocal GCC SysV interoperability."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


cozaic = Path(sys.argv[1]).resolve()
cc = os.environ.get("CC", "gcc")
here = Path(__file__).resolve().parent
rejects = [
    ("unaligned atomic", "struct __attribute__((packed)) P { char c; _Atomic unsigned n; };",
     "packed members require non-atomic integer elements without explicit alignment"),
    ("atomic packed object", "struct __attribute__((packed)) P { unsigned short x,y; };"
     " typedef _Atomic(struct P) AP;",
     "atomic objects with packed layout are not supported"),
    ("atomic incomplete alias", "struct P; typedef _Atomic(struct P) AP;"
     " struct __attribute__((packed)) P { unsigned short x,y; };",
     "atomic objects with packed layout are not supported"),
    ("atomic containing packed", "struct __attribute__((packed)) P { unsigned short x,y; };"
     " struct Outer { char x; struct P p; };"
     " typedef _Atomic(struct Outer) AP;",
     "atomic objects with packed layout are not supported"),
    ("symbol attribute in a record specifier",
     'struct __attribute__((visibility("hidden"))) P { char x; };',
     "unsupported GNU record attribute"),
    ("overalignment", "struct __attribute__((packed)) P { char c; _Alignas(8) unsigned n; };",
     "packed members require non-atomic integer elements without explicit alignment"),
    ("float", "struct __attribute__((packed)) P { char c; double x; };",
     "packed members require non-atomic integer elements without explicit alignment"),
    ("bit-field", "struct __attribute__((packed)) P { unsigned f:3; };",
     "packed bit-fields are not supported"),
    ("other attribute", "struct __attribute__((aligned(8))) P { char c; };",
     "unsupported GNU record attribute"),
    ("extra attribute", "struct __attribute__((packed,aligned(8))) P { char c; };",
     "unsupported GNU record attribute"),
    ("forward attribute", "struct __attribute__((packed)) P;",
     "packed attribute requires a record definition"),
    ("flex by value", "struct __attribute__((packed)) P { char tag; char bytes[]; };"
     " struct P read(struct P a) { return a; }",
     "cannot pass nested or flexible packed records by value"),
    ("nested by value", "struct __attribute__((packed)) P { char c; int n; };"
     " struct Outer { char tag; struct P inner; };"
     " int read(struct Outer a) { return a.inner.n; }",
     "cannot pass nested or flexible packed records by value"),
    ("nested-array call", "struct __attribute__((packed)) P { char c; int n; };"
     " struct Outer { char tag; struct P inner[2]; };"
     " extern int read(struct Outer);"
     " int send(struct Outer *p) { return read(*p); }",
     "cannot pass nested or flexible packed records by value"),
]
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp)
    for name in ("records.h", "producer.c", "consumer.c"):
        shutil.copyfile(here / "packed" / name, folder / name)
    for base in ("producer", "consumer"):
        subprocess.run([cc, "-std=c17", "-Werror", "-O0", "-c", f"{base}.c",
                        "-o", f"{base}-gcc.o"], cwd=folder, check=True)
        subprocess.run([str(cozaic), "--target=x86_64-linux-musl", "-c", f"{base}.c",
                        "-MMD", "-o", f"{base}-cozaic.o"], cwd=folder, check=True)
        assert (folder / f"{base}-cozaic.d").read_text() == f"{base}-cozaic.o: {base}.c records.h\n"
    for producer, consumer in (("gcc", "gcc"), ("gcc", "cozaic"),
                               ("cozaic", "gcc"), ("cozaic", "cozaic")):
        subprocess.run([cc, f"producer-{producer}.o", f"consumer-{consumer}.o", "-o", "check"],
                       cwd=folder, check=True)
        subprocess.run(["./check"], cwd=folder, check=True)
    for name, source, message in rejects:
        (folder / "reject.c").write_text(source + "\n")
        result = subprocess.run([str(cozaic), "--target=x86_64-linux-musl", "-c",
                                 "reject.c", "-MMD"], cwd=folder, capture_output=True, text=True)
        assert result.returncode and message in result.stderr, (name, result.stderr)
        assert not (folder / "reject.o").exists() and not (folder / "reject.d").exists(), name
print(f"GNU packed records: 4 producer/consumer combinations and {len(rejects)} negative cases PASS")
