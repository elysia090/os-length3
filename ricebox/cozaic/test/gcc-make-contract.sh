#!/bin/sh
# Observations from the existing GCC/Make path, not a Cozaic test result.
set -eu
export LC_ALL=C SOURCE_DATE_EPOCH=1700000000
CC_REFERENCE=${CC_REFERENCE:-gcc}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
cat > api.h <<'C'
#ifndef API_H
#define API_H
#include <stdint.h>
#define STEP_N 6
typedef struct { int32_t x, y; } pair;
extern int bias;
int abi(int,int,int,int,int,int,int);
pair step(pair p, int32_t n);
#endif
C
cat > step.c <<'C'
#include "api.h"
int bias = 3;
int abi(int a, int b, int c, int d, int e, int f, int g) {
    return a + 2*b + 3*c + 4*d + 5*e + 6*f + 7*g + bias;
}
pair step(pair p, int32_t n) { p.x += n; p.y *= n; return p; }
C
cat > main.c <<'C'
#include <stdio.h>
#include "api.h"
int main(void) {
    pair p = step((pair){4, 5}, STEP_N);
    int x = 7, i = 0, v[] = {11, 20};
    volatile int f = 0, t = 1;
    int l = f && ++x;
    int r = t || ++x;
    v[i++] += 5;
    unsigned q = 4294967295U;
    q /= 2U;
    printf("%d %d %d %d %d %d %d %u %d %d\n",
           p.x, p.y, l, r, x, i, v[0], q, abi(1,2,3,4,5,6,7), bias);
    return 0;
}
C
cat > Makefile <<'MAKE'
CFLAGS := -O2 -std=c17 -frandom-seed=cozaic-contract -MMD
all: app
app: main.o step.o
	$(CC) -Wl,--build-id=none -o $@ $^
-include main.d step.d
MAKE
printf 'cc-target='; "$CC_REFERENCE" -dumpmachine
printf 'cc-version='; "$CC_REFERENCE" -dumpfullversion
make -s CC="$CC_REFERENCE"
test -s main.d && test -s step.d
grep -q 'api.h' main.d && grep -q 'api.h' step.d
readelf -h main.o | grep -Eq 'Type:.*REL'
readelf -h main.o | grep -Eq 'Class:.*ELF64'
readelf -h main.o | grep -Eq 'Data:.*little endian'
readelf -h main.o | grep -Eq 'Machine:.*X86-64'
readelf -h app | grep -Eq 'Machine:.*X86-64'
for symbol in step abi bias; do
    readelf -rW main.o | grep -Eq "R_X86_64_.*[[:space:]]$symbol([[:space:]]|$)"
done
test "$(./app)" = '10 30 0 1 7 1 16 2147483647 143 3'
printf 'initial='; ./app
preprocessed=$("$CC_REFERENCE" -E -P -DVALUE=21 -x c - <<'C'
int preprocessed = VALUE * 2;
C
)
test "$preprocessed" = 'int preprocessed = 21 * 2;'
printf 'preprocessed=%s\n' "$preprocessed"
"$CC_REFERENCE" -O2 -S step.c -o step.s
test -s step.s
printf 'int broken( {\n' > bad.c
if "$CC_REFERENCE" -c bad.c -o rejected.o > reject.out 2> reject.err; then exit 1; fi
test ! -e rejected.o && grep -q 'error:' reject.err
echo 'invalid-input=rejected-without-object'
sha256sum main.o step.o app
test -z "$(make -n -s CC="$CC_REFERENCE")"
echo 'unchanged-make=no-build'
sed 's/#define STEP_N 6/#define STEP_N 9/' api.h > next.h && mv next.h api.h
cmds=$(make -n -s -W api.h CC="$CC_REFERENCE")
printf '%s\n' "$cmds" | grep -Eq -- '-c -o main.o main.c'
printf '%s\n' "$cmds" | grep -Eq -- '-c -o step.o step.c'
printf '%s\n' "$cmds" | grep -Eq -- '-o app main.o step.o'
make -s -W api.h CC="$CC_REFERENCE"
test "$(./app)" = '13 45 0 1 7 1 16 2147483647 143 3'
printf 'header-change='; ./app
sha256sum main.o step.o app
