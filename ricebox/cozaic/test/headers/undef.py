#!/usr/bin/env python3
"""Ordered -D/-U and source #undef through Cozaic, pinned GCC and GNU Make."""
import argparse
import os
from pathlib import Path
import shlex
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
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
fixture = Path(__file__).resolve().parent/'fixture'
makefile = '''include config.mk
app: unit.o oracle.o
	$(LINKER) -o $@ $^
unit.o: unit.c config.mk
	$(COMPILE) $(CPPFLAGS) -c $< -MMD
oracle.o: oracle.c
	$(LINKER) -c $< -o $@
-include unit.d
'''
epoch = 1700000000
cases = (
    # The first -U removes a middle slot. The header's #undef later
    # removes the tail. The trailing -U is a no-op.
    ('-DKEEP_LEFT=1 -DVALUE=3 -DKEEP_TAIL=31 -UVALUE -D VALUE=7 -U UNSET', b'7 11 45\n'),
    # A flag-order edit changes the earlier expansion and moves the
    # header deletion back to the middle. Other values must not change.
    ('-DKEEP_LEFT=1 -U VALUE -D VALUE=8 -DKEEP_TAIL=31', b'8 11 45\n'),
)
sequence = (fixture/'undef.c').read_text()
unseeded = sequence[sequence.index('int before('):]

with tempfile.TemporaryDirectory(prefix='cozaic-undef-') as work:
    work = Path(work)
    for key, comp in (('cozaic', [cozaic]), ('gcc', gcc)):
        d = work/key
        (d/'local').mkdir(parents=True)
        (d/'Makefile').write_text(makefile)
        (d/'unit.c').write_text(unseeded)
        (d/'local/undef.h').write_bytes((fixture/'local/undef.h').read_bytes())
        (d/'oracle.c').write_text('''#include <stdio.h>
int before(void), unexpanded(void), after(void);
int main(void) { printf("%d %d %d\\n", before(), unexpanded(), after()); }
''')
        for name in ('unit.c', 'oracle.c', 'local/undef.h'):
            os.utime(d/name, (epoch, epoch))
        build = [make, '-rR', '--no-print-directory', 'app', 'COMPILE='+shlex.join(comp), 'LINKER='+oracle]
        results = []
        for i, (flags, want) in enumerate(cases):
            (d/'config.mk').write_text('CPPFLAGS := '+flags+'\n')
            os.utime(d/'config.mk', (epoch + i*2, epoch + i*2))
            run([*build, '-q'], d, status=1)
            run(build, d)
            run([*build, '-q'], d)
            assert run(['./app'], d).stdout == want
            assert (d/'unit.d').read_bytes() == b'unit.o: unit.c local/undef.h\n'
            results.append((d/'unit.o').read_bytes())
            for name in ('unit.o', 'oracle.o', 'app'):
                os.utime(d/name, (epoch + i*2+1, epoch + i*2+1))
        assert results[0] != results[1]
        # Explicitly exercise stdin with no project file or Linux host fallback.
        for args, result in (
            (['-DVALUE=7', '-UVALUE'], b'VALUE'),
            (['-U', 'VALUE', '-DVALUE=8'], b'8'),
            (['-DVALUE=7', '-U', 'VALUE', '-DVALUE=8'], b'8'),
        ):
            mode = [*comp, *args, '-E', '-P', '-x', 'c', '-']
            r = run(mode, d, stdin=b'int value = VALUE;\n', settings=no_tools if key == 'cozaic' else env)
            assert r.stdout == b'int value = '+result+b';\n', r

    d = work/'cozaic'
    (d/'unit.c').write_text(sequence)
    cmd = [cozaic, '-c', 'unit.c', '-MMD']
    run(cmd, d, settings=no_tools)
    saved = [(d/i).read_bytes() for i in ('unit.o', 'unit.d')]
    for args, status, diag in (
        (['-U'], 2, b'-U needs a macro name'),
        (['-U', ''], 2, b'-U needs a macro name'),
        (['-U1VALUE'], 1, b'invalid command-line macro name for -U'),
        (['-UVALUE=1'], 1, b'invalid command-line macro name for -U'),
        (['-U', 'VALUE '], 1, b'invalid command-line macro name for -U'),
        (['-U'+'A'*64], 1, b'invalid command-line macro name for -U'),
        (['-UVALUE']*129, 2, b'too many command-line macro options'),
    ):
        r = run([*cmd, *args], d, status=status, settings=no_tools)
        assert diag in r.stderr and not r.stdout, r
        assert [(d/i).read_bytes() for i in ('unit.o', 'unit.d')] == saved
    (d/'local/undef.h').write_text('// preceding line\n#undef VALUE extra\n')
    r = run(cmd, d, status=1, settings=no_tools)
    assert b'local/undef.h:2:8: error: #undef requires one bounded macro name' in r.stderr, r
    assert [(d/i).read_bytes() for i in ('unit.o', 'unit.d')] == saved
    # Recover one slot from a full table. The untouched tail still expands;
    # the old name does not get accidentally revived by the insertion.
    full = ''.join(f'#define K{i:03d} {i}\n' for i in range(128))
    full += '#undef K031\n#define K128 2\nint a = K127 + K128;\nint K031;\n'
    (d/'unit.c').write_text(full)
    r = run([cozaic, '-E', '-P', 'unit.c'], d, settings=no_tools)
    assert r.stdout.endswith(b'int a = 127 + 2;\nint K031;\n')
    assert not list(d.rglob('.cozaic-*.tmp'))

print('PASS: GNU Make '+run([make, '--version']).stdout.decode().splitlines()[0].removeprefix('GNU Make ') +
      ', pinned GCC 16.2.0, ordered -D/-U, header #undef, stdin parity, table reuse and retained outputs')
