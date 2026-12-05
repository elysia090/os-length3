#!/usr/bin/env python3
"""C17 ordering of qualified void-pointer pairs, without void arithmetic."""
import argparse
from pathlib import Path
import subprocess


parser = argparse.ArgumentParser(description=__doc__)
for name in ("compiler", "reference-cc", "results"):
    parser.add_argument("--" + name, type=Path, required=True)
args = parser.parse_args()
compiler, gcc, out = (p.resolve() for p in (args.compiler, args.reference_cc, args.results))
out.mkdir(parents=True)


def run(argv, success=True):
    result = subprocess.run(argv, cwd=out, capture_output=True, timeout=30)
    assert (result.returncode == 0) == success, (argv, result.stderr)
    return result


# Function body taken from SQLite 3.54.1's lookasideMallocSize; only
# the enclosing declarations are abridged, and the exported wrapper
# drives all offsets through the usual qualified-void conversion.
(out / "order.c").write_text("""\
typedef struct { struct { void *pMiddle; int szTrue; } lookaside; } sqlite3;
#define LOOKASIDE_SMALL 128
static int lookasideMallocSize(sqlite3 *db, const void *p){
#ifndef SQLITE_OMIT_TWOSIZE_LOOKASIDE
  return p<db->lookaside.pMiddle ? db->lookaside.szTrue : LOOKASIDE_SMALL;
#else
  return db->lookaside.szTrue;
#endif
}
int split(void *middle,const void *p) {
    sqlite3 db={{middle,920}};
    return lookasideMallocSize(&db,p);
}
int order(const void *a,volatile void *b) {
    return (a<b) + 2*(a<=b) + 4*(a>b) + 8*(a>=b);
}
""")
(out / "runner.c").write_text("""\
int split(void *,const void *);
int order(const void *,volatile void *);
int main(void){
    unsigned char data[64];
    for(int i=0;i<=64;i++){
        if(split(data+32,data+i)!=(i<32?920:128))return 1;
        for(int j=0;j<=64;j++){
            int expected=(i<j)+2*(i<=j)+4*(i>j)+8*(i>=j);
            if(order(data+i,data+j)!=expected)return 2;
        }
    }
    return 0;
}
""")
ref = [gcc, "-std=c17", "-pedantic-errors"]
run([*ref, "-c", "order.c", "-o", "gcc.o"])
run([*ref, "gcc.o", "runner.c", "-o", "gcc-reference"])
run(["./gcc-reference"])
for flags in ([], ["--target=x86_64-linux-musl"]):
    run([compiler, *flags, "-c", "order.c", "-MD", "-o", "keep.o"])
    run([*ref, "keep.o", "runner.c", "-o", "verify"])
    run(["./verify"])
    old_object, old_deps = (out / "keep.o").read_bytes(), (out / "keep.d").read_bytes()
    rejected = (
        ("int f(void *p,int *q){return p<q;}\n", b"incompatible operands for pointer operation"),
        ("int f(int *p,const void *q){return p>=q;}\n", b"incompatible operands for pointer operation"),
        ("int f(int (*p)(void),int (*q)(void)){return p>q;}\n", b"incompatible operands for pointer operation"),
        ("void *f(void *p){return p+1;}\n", b"pointer arithmetic"),
        ("long f(void *p,const void *q){return p-q;}\n", b"pointer arithmetic"),
    )
    for src, reason in rejected:
        (out / "bad.c").write_text(src)
        failure = run([compiler, *flags, "-c", "bad.c", "-MD", "-o", "keep.o"], success=False)
        assert reason in failure.stderr, failure.stderr
        assert (out / "keep.o").read_bytes() == old_object
        assert (out / "keep.d").read_bytes() == old_deps
print("C17 void-pointer ordering: 4225 pair orders and 65 lookaside splits, in both profiles")
