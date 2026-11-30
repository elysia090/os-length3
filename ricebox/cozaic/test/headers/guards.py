#!/usr/bin/env python3
"""Bounded guards and empty macros through real Cozaic, GCC and Make."""
import argparse
import os
import random
from pathlib import Path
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
oracle = os.environ.get('CC_ORACLE', 'cc')
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
          'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(k, None)
no_tools = {**env, 'PATH': ''}


def run(cmd, cwd=None, *, stdin=None, status=0, settings=env):
    r = subprocess.run(cmd, cwd=cwd, input=stdin, env=settings, capture_output=True, timeout=10)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


target = run([gcc, '-dumpmachine']).stdout.decode().strip()
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert version == '16.2.0', version
assert run([make, '--version']).stdout.splitlines()[0] == b'GNU Make 4.4.1'
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
fixture = Path(__file__).resolve().parent/'fixture'
epoch = 1700000000
makefile = '''app: guards.o driver.o
	$(LINKER) -o $@ $^
guards.o: guards.c
	$(COMPILE) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include guards.d
'''

with tempfile.TemporaryDirectory(prefix='cozaic-guards-') as work:
    work = Path(work)
    for name, comp in (('cozaic', [cozaic]), ('gcc', gcc)):
        d = work/name
        (d/'local').mkdir(parents=True)
        (d/'Makefile').write_text(makefile)
        (d/'driver.c').write_text('''#include <stdio.h>
int grouped(int);
int main(void) { printf("%d\\n", grouped(3)); }
''')
        shutil.copyfile(fixture/'guards.c', d/'guards.c')
        shutil.copyfile(fixture/'local/guard.h', d/'local/guard.h')
        for name in ('guards.c', 'driver.c', 'local/guard.h'):
            os.utime(d/name, (epoch, epoch))
        args = [make, '-rR', '--no-print-directory', 'app',
                'COMPILE='+shlex.join(comp), 'LINKER='+oracle]
        run(args, d)
        run([*args, '-q'], d)
        assert run(['./app'], d).stdout == b'11\n'
        deps = b'guards.o: guards.c local/guard.h\n'
        assert (d/'guards.d').read_bytes() == deps  # duplicate reads and inactive includes are absent
        for name in ('app','guards.o','driver.o'):
            os.utime(d/name, (epoch+1, epoch+1))
        header = d/'local/guard.h'
        header.write_bytes(header.read_bytes().replace(b'return 7', b'return 8'))
        os.utime(header, (epoch+2, epoch+2))
        run([*args, '-q'], d, status=1)
        run(args, d)
        run([*args, '-q'], d)
        assert run(['./app'], d).stdout == b'12\n'
        assert (d/'guards.d').read_bytes() == deps
        for flags, want in (
            ([], b''),
            (['-DEMPTY='], b'int enabled = 1;\n'),
            (['-DEMPTY=', '-UEMPTY'], b''),
        ):
            r = run([*comp, *flags, '-E', '-P', '-x', 'c', '-'], d,
                    stdin=b'#ifdef EMPTY\nint enabled = 1;\n#endif\n')
            assert b''.join(line for line in r.stdout.splitlines(keepends=True) if line.strip()) == want

        # Produce and link an actual object: #else does not re-evaluate a
        # predicate after the selected arm changes the macro map.
        shutil.copyfile(fixture/'otherwise.c', d/'otherwise.c')
        shutil.copyfile(fixture/'local/otherwise.h', d/'local/otherwise.h')
        run([*comp, '-c', 'otherwise.c', '-MMD'], d)
        deps = b'otherwise.o: otherwise.c local/otherwise.h\n'
        assert (d/'otherwise.d').read_bytes() == deps
        (d/'selected.c').write_text('int otherwise(void);\nint main(void) {return otherwise()!=20;}\n')
        run([oracle, 'selected.c', 'otherwise.o', '-o', 'selected'], d)
        run(['./selected'], d)

    d = work/'cozaic'
    pp = [cozaic, '-E', '-P', '-x', 'c', '-']
    data = b'#define EMPTY\nx EMPTY y\nx+EMPTY+1\nEMPTY\n'
    r = run(pp, d, stdin=data, settings=no_tools)
    assert r.stdout == b'\nx  y\nx+ +1\n\n', r.stdout
    deep = b'#ifdef PRESENT\n'*64 + b'int marker = 64;\n' + b'#endif\n'*64
    r = run([cozaic, '-DPRESENT=', *pp[1:]], d, stdin=deep, settings=no_tools)
    assert b'int marker = 64;' in r.stdout
    too_deep = b'#ifdef BAD\n' + deep + b'#endif\n'
    # Use and clear the last mask bit, repeat that depth, then use the
    # lowest bit. Generate expected output independently with pinned GCC.
    last = b'#ifdef SET\n'*63
    last += (b'#ifndef SET\n#else\nint end;\n#endif\n')*2
    last += b'#endif\n'*62 + b'#else\nint wrong;\n#endif\n'
    compare = ([cozaic, '-DSET=', *pp[1:]], [*gcc, '-DSET=', *pp[1:]])
    r, g = [run(cmd, d, stdin=last).stdout for cmd in compare]
    assert r.split() == g.split() == b'int end; int end;'.split()

    # Mix the three skip relations (s=0, s=d, 0<s<d) and reuse bits
    # at arbitrary depths. Exercise both predicates and optional else.
    rng = random.Random(80421)
    def group(depth):
        directive = rng.choice(('#ifdef', '#ifndef'))
        name = rng.choice(('SET', 'UNSET'))
        pairs = []
        for _ in range(1+rng.randrange(3)):
            if depth and rng.randrange(2):
                pairs.append(group(depth-1))
            else:
                pairs.append(f'int mark_{rng.randrange(100000)};\n')
        then = ''.join(pairs)
        otherwise = '#else\n'+f'int mark_{rng.randrange(100000)};\n' if rng.randrange(3) else ''
        if otherwise and depth and rng.randrange(2):
            otherwise += group(depth-1)
        return f'{directive} {name}\n{then}{otherwise}#endif\n'
    for _ in range(100):
        data = ''.join(group(5) for _ in range(2)).encode()
        r, g = [run(cmd, d, stdin=data).stdout for cmd in compare]
        assert r.split() == g.split(), (data, r, g)

    # Only the closing directive's same-line tail gains block trivia.
    for close in (b'#endif/**/', b'#endif /* text * / * */ /* second */ // last',
                  b'#endif /* ### */\r', b'#endif // old line-comment tail'):
        text = b'#if 1\n#if 0\nhidden\n' + close + b'\nkept\n' + close+b'\nend\n'
        r, g = [run(cmd, d, stdin=text).stdout for cmd in compare]
        assert r.split() == g.split() == [b'kept', b'end'], (close, r, g)
    # GCC rejects a duplicate even if an outer group is not active.
    duplicate = b'#ifdef OUTER\n#ifdef INNER\n#else\n#else\n#endif\n#endif\n'
    assert b"'#else' after '#else'" in run([*gcc, *pp[1:]], d, stdin=duplicate, status=1).stderr
    saved = [(d/i).read_bytes() for i in ('guards.o', 'guards.d')]
    for data, msg in (
        (too_deep, b'guards.c:65:1: error: conditional nesting exceeds 64 groups'),
        (b'#endif\n', b'guards.c:1:1: error: #endif has no matching conditional'),
        (b'#ifdef UNKNOWN\n', b'guards.c:2:1: error: unterminated preprocessing conditional'),
        (b'#ifdef\n#endif\n', b'guards.c:1:7: error: conditional requires one bounded macro name'),
        (b'#ifdef UNKNOWN\n#endif extra\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#if 0\n#endif /* c */ extra\n', b'guards.c:2:16: error: #endif takes no argument'),
        (b'#if 0\n#endif /*/\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#if 0\n#endif /* c\n*/\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#else\n', b'guards.c:1:1: error: #else has no matching conditional'),
        (b'#ifdef UNKNOWN\n#else extra\n#endif\n', b'guards.c:2:7: error: #else takes no argument'),
        (duplicate, b'guards.c:4:1: error: #else after #else'),
        (b'#ifdef UNKNOWN\n#elifdef UNDEFINED\n#endif\n', b'unsupported preprocessing directive'),
        (b'#ifdef UNKNOWN\n  \0\n#endif\n', b'guards.c:2:3: error: source must be non-NUL ASCII'),
    ):
        (d/'guards.c').write_bytes(data)
        r = run([cozaic, '-c', 'guards.c', '-MMD'], d, status=1, settings=no_tools)
        assert msg in r.stderr and not r.stdout, (data[:50], r)
        assert [(d/i).read_bytes() for i in ('guards.o', 'guards.d')] == saved
    assert not list(d.rglob('.cozaic-*.tmp'))

print('PASS: GCC 16.2.0 and GNU Make: duplicate guards, skipped comments and includes, '
      'empty macro spacing, header rebuild, alternate-arm parity and retained outputs')
