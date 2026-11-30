#!/usr/bin/env python3
"""GCC/Make parity for real feature gates, typed comparisons, and #elif."""
import argparse
import os
from pathlib import Path
import random
import re
import shlex
import shutil
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
a = p.parse_args()
cozaic = str(a.compiler.resolve())
root = a.reference_root.resolve()
gcc = str(root/'usr/bin/gcc')
make = str(root/'usr/bin/make')
linker = os.getenv('CC_ORACLE', 'cc')
env = {**os.environ, 'LC_ALL': 'C'}
for k in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
          'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(k, None)
no_path = {**env, 'PATH': ''}


def run(cmd, cwd=None, *, source=None, status=0, settings=env):
    r = subprocess.run(cmd, cwd=cwd, input=source, env=settings, timeout=15, capture_output=True)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


target = run([gcc, '-dumpmachine']).stdout.decode().strip()
ver = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert ver == '16.2.0', ver
assert run([make, '--version']).stdout.splitlines()[0] == b'GNU Make 4.4.1'
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{ver}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors']
here = Path(__file__).resolve().parent
fixture = here/'fixture'
pp = ['-E', '-P', '-x', 'c', '-']


def compare(source, expect, flags=()):
    for compiler, settings in (([cozaic], no_path), (gcc, env)):
        actual = run([*compiler, *flags, *pp], source=source, settings=settings).stdout.split()
        assert actual == expect, (compiler[0], flags, source, actual, expect)


def condition(source_file, directives, contained):
    lines = [line for line in source_file.read_bytes().splitlines()
             if re.match(rb'^#[ \t]*(?:'+directives+rb')[ \t]+', line) and contained in line]
    assert len(lines) == 1, (source_file, contained, lines)
    return lines[0]


# Feed the actual branch header text, not retyped examples. The marker
# bodies intentionally do not stand in for whole Wayland/libc compiles.
ricebox = here.parents[2]
wayland = ricebox/'everyday/test/wayland/server.c'
first = condition(wayland, b'if', b'EVERYDAY_TEST_QUICKSHELL')
probe = first+b'\nyes\n#else\nno\n#endif\n'
for flags, want in (([], b'no'), (['-DEVERYDAY_TEST_QUICKSHELL'], b'yes'),
                    (['-DEVERYDAY_TEST_ALPHA_FIXTURE=0'], b'yes')):
    compare(probe, [want], flags)

musl = root/'usr/include/features.h'
first = condition(musl, b'if', b'__STDC_VERSION__ >= 199901L || defined(__cplusplus)')
probe = first+b'\nkeyword\n#elif !defined(__GNUC__)\nblank\n#else\nalias\n#endif\n'
reset = ['-U__STDC_VERSION__', '-U__GNUC__']
for flags, want in (([], b'blank'), (['-D__STDC_VERSION__=199901'], b'keyword'),
                    (['-D__STDC_VERSION__=199900', '-D__GNUC__=16'], b'alias'),
                    (['-D__cplusplus=202002'], b'keyword')):
    compare(probe, [want], [*reset, *flags])

zdict = root/'usr/include/zdict.h'
second = condition(zdict, b'elif', b'(__GNUC__ >= 4) && !defined(__MINGW32__)')
probe = b'#ifdef ZDICTLIB_VISIBILITY\noverride\n'+second+b'\nvisibility\n#else\nplain\n#endif\n'
for flags, want in ((['-D__GNUC__=16'],b'visibility'),
                    (['-D__GNUC__=3'],b'plain'),
                    (['-D__GNUC__=16','-D__MINGW32__'],b'plain'),
                    (['-DZDICTLIB_VISIBILITY='],b'override')):
    compare(probe, [want], ['-U__GNUC__', *flags])

# The pinned zlib conditions intentionally distinguish an absent or
# empty macro from an explicit zero, without a numeric replacement
# string pass. Copy only the relevant directives, not the whole header.
zconf = root/'usr/include/zconf.h'
z_reset = condition(zconf, b'if', b'-_LARGEFILE64_SOURCE - -1')
z_check = condition(zconf, b'if', b'_LFS64_LARGEFILE-0')
z_want = condition(zconf, b'if', b'_FILE_OFFSET_BITS-0')
probe = (z_reset+b'\n#undef _LARGEFILE64_SOURCE\n#endif\n'+
         z_check+b'\n#define Z_LFS64\n#endif\n'+z_want+b'\n#define Z_WANT64\n#endif\n'+
         b'#ifdef _LARGEFILE64_SOURCE\nkeep\n#endif\n#ifdef Z_LFS64\nlfs\n#endif\n'
         b'#ifdef Z_WANT64\nwant64\n#endif\n')
for definitions, want in (
    ([], []),
    (['_LARGEFILE64_SOURCE=', '_LFS64_LARGEFILE=', '_FILE_OFFSET_BITS=64'], [b'keep']),
    (['_LARGEFILE64_SOURCE=0', '_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS=64'], [b'lfs', b'want64']),
    (['_LARGEFILE64_SOURCE=1', '_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS=32'], [b'keep', b'lfs']),
    (['_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS='], [b'lfs']),
):
    compare(probe, want, ['-D'+x for x in definitions])

curses = root/'usr/include/curses.h'
wide = condition(curses, b'if', b'_XOPEN_SOURCE - 0 >= 500')
deprecated = condition(curses, b'if', b'__GNUC_MINOR__ - 0 >= 2')
probe = wide+b'\nwide\n#endif\n'+deprecated+b'\ndeprecated\n#endif\n'
for major, minor, xopen, want in (
    (3, 1, 499, []), (3, 2, 499, [b'deprecated']),
    (2, 9, 500, [b'wide']), (4, 0, 500, [b'wide', b'deprecated']),
):
    compare(probe, want, ['-U__GNUC__', '-U__GNUC_MINOR__', f'-D__GNUC__={major}',
                         f'-D__GNUC_MINOR__={minor}', f'-D_XOPEN_SOURCE={xopen}'])

positives = (
    ('1 || 0 && 0', True), ('(1 || 0) && 0', False), ('0 == 1 < 2', False),
    ('0 == 1 == 0', True), ('2 < 1 < 3', True), ('!2 == 0', True),
    ('!!(0||1)', True), ('1 || defined(DONT_LOOK_UP)', True),
    ('0 && defined(DONT_LOOK_UP)', False), ('defined EMPTY', True),
    ('!defined(UNDEFINED) && !UNDEFINED', True), ('EMPTY 1 EMPTY', True),
    ('VALUE >= 4 && VALUE <= 4L', True),
    ('+010 == 8 && 0xFUL == 15 && 017lu == 15', True),
    ('-1 < 1LL', True), ('-1 > 1u', True), ('-1 < 1U', False),
    ('-1 == 18446744073709551615ULL', True), ('-1U > 0', True),
    ('0xffffffffffffffff == -1', True), ('01000000000000000000000 > 0', True),
    ('0x8000000000000000 > 9223372036854775807L', True),
    ('-9223372036854775807ll < 0', True),
    ('8 - 3 - 2 == 3', True), ('8 - (3 - 2) == 3', False),
    ('8 - 3 + 2 == 7', True), ('1 + 2 < 3', False), ('4 == 2 + 2', True),
    ('-1 + 0U > 0', True), ('-1 + 0L > 0', False),
    ('0U - 1 == 18446744073709551615ULL', True),
    ('18446744073709551615ULL + 1 == 0', True),
    ('(-9223372036854775807L - 1) - 1U == 9223372036854775807U', True),
    ('0 && (9223372036854775807L + 1)', False),
    ('1 || (-9223372036854775807L - 2)', True),
    ('1 || -(-9223372036854775807L - 1)', True),
    ('('*64+'1'+')'*64, True),
)
data = b''.join(f'#if {expr}\nyes\n#else\nno\n#endif\n'.encode() for expr, _ in positives)
compare(data, [b'yes' if yes else b'no' for _, yes in positives],
        ['-DEMPTY=', '-DVALUE=4'])
compare(b'#if 0\n#if unsupported()\nwrong\n#endif\n#elif 1\none\n'
        b'#elif 1 / 0\nwrong\n#elif undefined_macro()\nwrong\n#else\nwrong\n#endif\n',
        [b'one'])
compare(b'#if 1\nfirst\n#elif 123 /* a skipped condition\n#endif\n*/\n'
        b'#elif 0\nwrong\n#endif\nafter\n', [b'first', b'after'])

# Independent integer arithmetic determines both expected value and
# overflow on a Cartesian matrix around the sign/word boundaries.
high = 1 << 63
mask = 2*high-1
words = [(x, False) for x in (-high, 1-high, -1, 0, 1, high-2, high-1)]
words += [(x, True) for x in (0, 1, high-1, high, mask)]
def c_word(x, uns):
    return (f'(-{high-1}L - 1)' if not uns and x == -high else
            f'({x}{"U" if uns else "L"})')

matrix = []
overflows = []
for aa, au in words:
    for bb, bu in words:
        for op in ('+', '-'):
            expr = f'{c_word(aa,au)} {op} {c_word(bb,bu)}'
            result = aa+bb if op == '+' else aa-bb
            uns = au or bu
            if uns:
                result &= mask
            elif not -high <= result < high:
                overflows.append(expr)
                continue
            # Use both the bit result and a following comparison that
            # promotes -1 only if the result carries unsigned type.
            check = int(result < (mask if uns else -1))
            matrix.append(f'#if (({expr}) == {c_word(result,uns)}) && (({expr}) < -1) == {check}\n'
                          'pass\n#else\nwrong\n#endif\n')
compare(''.join(matrix).encode(), [b'pass']*len(matrix))
for expr in overflows:
    data = f'#if {expr}\nyes\n#endif\n'.encode()
    native = run([cozaic, *pp], source=data, status=1, settings=no_path)
    assert not native.stdout and b'signed integer overflow' in native.stderr
    assert b'integer overflow' in run([*gcc, *pp], source=data, status=1).stderr

# The two skip flags may occupy both bits at the maximum group level.
deep = b'#if 1\n'*64 + b'last\n#elif 1 / 0\nwrong\n#else\nwrong\n'
deep += b'#endif\n' + b'#elif 0\nwrong\n#endif\n'*63
compare(deep, [b'last'])

rng = random.Random(349831)
atoms = ('0', '1', '-1', '010', '5L', '0x9999999999999999',
         '18446744073709551615ULL', 'VALUE', 'UNDEFINED', 'defined EMPTY')
operators = ('&&', '||', '==', '!=', '<', '<=', '>', '>=', '+', '-')

def expression(depth):
    if not depth or rng.randrange(3) == 0:
        return rng.choice(atoms)
    lhs = expression(depth-1)
    if rng.randrange(4) == 0:
        return '!('+lhs+')'
    rhs = expression(depth-1)
    text = f'{lhs} {rng.choice(operators)} {rhs}'
    return '('+text+')' if rng.randrange(2) else text

def group(depth):
    data = []
    for i in range(rng.randrange(1, 4)):
        data.append(('#elif ' if i else '#if ')+expression(2)+'\n')
        data.append(f'word_{rng.randrange(100000)}\n')
        if depth and rng.randrange(3) == 0:
            data.append(group(depth-1))
    if rng.randrange(2):
        data.append(f'#else\nalternative_{rng.randrange(100000)}\n')
    data.append('#endif\n')
    return ''.join(data)

for _ in range(8):
    tree = ''.join(group(4) for _ in range(16)).encode()
    flags = ['-DVALUE=4', '-DEMPTY=']
    expected = run([*gcc, *flags, *pp], source=tree).stdout.split()
    compare(tree, expected, flags)

epoch = 1700000000
makefile = '''app: conditions.o additive.o driver.o
	$(LINKER) -o $@ $^
conditions.o: conditions.c
	$(COMPILE) -c $< -MMD
additive.o: additive.c
	$(COMPILE) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include conditions.d additive.d
'''
with tempfile.TemporaryDirectory(prefix='cozaic-condition-') as tmp:
    for name, compiler in (('cozaic', [cozaic]), ('gcc', gcc)):
        work = Path(tmp)/name
        (work/'local').mkdir(parents=True)
        (work/'Makefile').write_text(makefile)
        (work/'driver.c').write_text(r'''#include <stdio.h>
int selected(void), already_selected(void), additive_value(void), additive_order(void);
int main(void) { printf("%d %d %d %d\n", selected(), already_selected(), additive_value(), additive_order()); }
''')
        inputs = ('conditions.c', 'local/mode.h', 'additive.c', 'local/additive.h')
        for file in inputs:
            shutil.copyfile(fixture/file, work/file)
        for file in (*inputs, 'driver.c'):
            os.utime(work/file, (epoch, epoch))
        cmd = [make, '-rR', '--no-print-directory', 'app',
               'COMPILE='+shlex.join(compiler), 'LINKER='+linker]
        run(cmd, work)
        deps = b'conditions.o: conditions.c local/mode.h\n'
        additive_deps = b'additive.o: additive.c local/additive.h\n'
        assert (work/'conditions.d').read_bytes() == deps
        assert (work/'additive.d').read_bytes() == additive_deps
        assert run(['./app'], work).stdout == b'4 7 64 7\n'
        run([*cmd, '-q'], work)
        outputs = ('conditions.o','additive.o','driver.o','app')
        for file in outputs:
            os.utime(work/file, (epoch+1, epoch+1))
        (work/'local/mode.h').write_text('#define MODE 3\n')
        os.utime(work/'local/mode.h', (epoch+2, epoch+2))
        run([*cmd, '-q'], work, status=1)
        assert b'additive.c' not in run([*cmd, '-n'], work).stdout
        run(cmd, work)
        run([*cmd, '-q'], work)
        assert (work/'conditions.d').read_bytes() == deps
        assert run(['./app'], work).stdout == b'3 7 64 7\n'
        for file in outputs:
            os.utime(work/file, (epoch+3, epoch+3))
        (work/'local/additive.h').write_text('#define FILE_BITS 32\n')
        os.utime(work/'local/additive.h', (epoch+4, epoch+4))
        run([*cmd, '-q'], work, status=1)
        recipes = run([*cmd, '-n'], work).stdout.split()
        assert b'additive.c' in recipes and b'conditions.c' not in recipes and b'driver.c' not in recipes
        run(cmd, work)
        run([*cmd, '-q'], work)
        assert (work/'additive.d').read_bytes() == additive_deps
        assert run(['./app'], work).stdout == b'3 7 32 7\n'

    w = Path(tmp)/'cozaic'
    saved = [(w/n).read_bytes() for n in ('conditions.o', 'conditions.d')]
    errors = (
        (b'#if 0\n#if 0\n#else\n#elif 0\n#endif\n#endif\n', b'4:1: error: #elif after #else'),
        (b'#elif 1\n', b'1:1: error: #elif has no matching conditional'),
        (b'#if 0\n#elif\n#endif\n', b'2:6: error: expected conditional operand'),
        (b'#if 1 || (\n#endif\n', b'expected conditional operand'),
        (b'#if 1 || defined(M + 1)\n#endif\n', b"expected ')' after defined operand"),
        (b'#define E\n#if 0 && E\n#endif\n', b'expected conditional operand'),
        (b'#if 1 || 08\n#endif\n', b'invalid conditional integer token'),
        (b'#if 0x10000000000000000U\n#endif\n', b'conditional integer exceeds uintmax_t'),
        (b'#if 9223372036854775808\n#endif\n', b'decimal conditional integer exceeds intmax_t'),
        (b'#if --1\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 1++2\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 0 && (1 +)\n#endif\n', b'expected conditional operand'),
        (b'#if 9223372036854775807L + 1\n#endif\n', b'1:26: error: signed integer overflow'),
        (b'#if -9223372036854775807L - 2\n#endif\n', b'1:27: error: signed integer overflow'),
        (b'#if -(-9223372036854775807L - 1)\n#endif\n', b'1:5: error: signed integer overflow'),
        (b'#if 1 || 1 / 0\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 1 << 2\n#endif\n', b'unsupported conditional expression token'),
        (b'#if '+b'('*65+b'1'+b')'*65+b'\n#endif\n', b'conditional expression nesting exceeds 64'),
        (b'#define defined 1\n', b'defined cannot be a macro name'),
    )
    for data, message in errors:
        (w/'conditions.c').write_bytes(data)
        result = run([cozaic, '-c', 'conditions.c', '-MMD'], w, status=1, settings=no_path)
        assert message in result.stderr, (data, message, result.stderr)
        assert [(w/n).read_bytes() for n in ('conditions.o', 'conditions.d')] == saved
    assert not list(w.rglob('.cozaic-*.tmp'))

print(f'PASS: real Wayland/musl/Zstd/zlib/curses conditions, {len(matrix)} arithmetic pairs '
      f'plus {len(overflows)} signed rejects, GCC 16.2.0 + Make 4.4.1 isolated 4→3 and 64→32 rebuilds, '
      'lazy #elif and retained artifacts')
