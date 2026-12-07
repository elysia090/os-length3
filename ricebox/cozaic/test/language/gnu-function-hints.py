#!/usr/bin/env python3
"""Check the bounded GNU function-hint grammar and GCC cross-linking."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile


compiler = Path(sys.argv[1]).resolve()
cc = os.environ.get("CC", "cc")
prefix = [str(compiler), "--target=x86_64-linux-musl", "-c", "unit.c", "-o", "unit.o", "-MMD"]
positive = """\
typedef unsigned long size_type;
__attribute__((malloc,alloc_size(1),noinline)) void *allocate(size_type);
__attribute__((__malloc__,__alloc_size__(1,2),__noinline__)) void *allocate2(size_type,size_type);
extern void release(void *);
__attribute__((noinline,visibility("hidden"))) int use_allocations(void) {
    unsigned char *p = allocate(8), *q = allocate2(4,2);
    if (!p || !q) return 1;
    p[7] = 77;
    q[7] = 88;
    int result = p[7] + q[7];
    release(p);
    release(q);
    return result;
}
"""
driver = """\
#include <stdlib.h>
void *allocate(size_t n) { return malloc(n); }
void *allocate2(size_t n,size_t m) { return calloc(n,m); }
void release(void *p) { free(p); }
int use_allocations(void);
int main(void) { return use_allocations()!=165; }
"""

rejects = [
    ("layout", "__attribute__((packed)) struct S { char tag; long payload; };",
     "unsupported GNU declaration attribute"),
    ("calling convention", "__attribute__((noinline, ms_abi)) int f(int);",
     "unsupported GNU declaration attribute"),
    ("object alignment", "__attribute__((aligned(16))) int n;",
     "unsupported GNU declaration attribute"),
    ("symbol alias", "__attribute__((alias(\"other\"))) void f(void);",
     "unsupported GNU declaration attribute"),
    ("wrong declaration", "__attribute__((noinline)) int n;",
     "GNU function attributes require a function declaration"),
    ("tag only", "__attribute__((noinline)) struct S;",
     "GNU function attributes require a function declaration"),
    ("typedef", "__attribute__((noinline)) typedef int F(int);",
     "GNU function attributes require a function declaration"),
    ("parameter", "int f(__attribute__((noinline)) int value);",
     "invalid parameter declaration specifier"),
    ("member", "struct S { __attribute__((noinline)) int value; };",
     "invalid record member declaration specifier"),
    ("local", "int f(void) { __attribute__((noinline)) int v=3; return v; }",
     "GNU function attributes require file scope"),
    ("wrong return type", "__attribute__((malloc)) int f(void);",
     "allocation attributes require a pointer return type"),
    ("zero argument", "__attribute__((alloc_size(0))) void *f(int);",
     "alloc_size requires a positive parameter index"),
    ("non-integer argument", "__attribute__((alloc_size(1))) void *f(double);",
     "alloc_size must name integer parameters"),
    ("out of range argument", "__attribute__((alloc_size(2))) void *f(int);",
     "alloc_size must name integer parameters"),
    ("three arguments", "__attribute__((alloc_size(1,2,3))) void *f(int,int,int);",
     "expected ) after alloc_size"),
    ("deallocator argument", "__attribute__((malloc(free))) void *f(void);",
     "expected ) after GNU attributes"),
    ("missing delimiter", "__attribute__((noinline) int f(void);",
     "expected ) after GNU attribute list"),
]

with tempfile.TemporaryDirectory() as directory:
    folder = Path(directory)
    unit, obj, dep = (folder / file for file in ("unit.c", "unit.o", "unit.d"))
    unit.write_text(positive)
    subprocess.run(prefix, cwd=folder, check=True)
    assert dep.read_text() == "unit.o: unit.c\n"
    symbols = subprocess.check_output(["readelf", "-sW", obj], text=True)
    assert any("GLOBAL HIDDEN" in line and line.split()[-1] == "use_allocations"
               for line in symbols.splitlines()), symbols
    (folder / "oracle.c").write_text(driver)
    subprocess.run([cc, "oracle.c", "unit.o", "-o", "witness"], cwd=folder, check=True)
    subprocess.run(["./witness"], cwd=folder, check=True)
    obj.unlink()
    dep.unlink()
    for name, src, diagnostic in rejects:
        unit.write_text(src + "\n")
        result = subprocess.run(prefix, cwd=folder, capture_output=True, text=True)
        assert result.returncode and diagnostic in result.stderr, (name, result.stderr)
        assert not obj.exists() and not dep.exists(), name
    unit.write_text(positive)
    result = subprocess.run(prefix[:1] + prefix[2:], cwd=folder, capture_output=True, text=True)
    assert result.returncode and not obj.exists() and not dep.exists()
print(f"GNU function hints: GCC link/run and {len(rejects)+1} negative cases PASS")
