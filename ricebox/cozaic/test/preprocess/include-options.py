#!/usr/bin/env python3
"""Ordered hosted -I and -nostdinc through the native CLI."""
import argparse
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--compiler', required=True, type=Path)
a = p.parse_args()
compiler = a.compiler.resolve()
hosted = [compiler, '--target=x86_64-linux-musl']


def run(args, cwd, status=0):
    r = subprocess.run(args, cwd=cwd, capture_output=True, timeout=20)
    assert r.returncode == status, (args, r.returncode, r.stderr)
    return r


with tempfile.TemporaryDirectory(prefix='cozaic-include-options-') as scratch:
    d = Path(scratch)
    for sub in ('src', 'first', 'second', 'root/usr/include'):
        (d / sub).mkdir(parents=True)
    (d / 'src/unit.c').write_text(
        '#include "value.h"\n#include <only.h>\n'
        'int result(void) { return VALUE + ONLY; }\n')
    (d / 'first/value.h').write_text('#define VALUE 2\n')
    (d / 'second/value.h').write_text('#define VALUE 17\n')
    (d / 'second/only.h').write_text('#define ONLY 5\n')
    (d / 'root/usr/include/only.h').write_text('#define ONLY 99\n')
    (d / 'driver.c').write_text(
        'int result(void); int main(void) { return result() != EXPECT; }\n')
    for options, deps, expected in (
        (['-Ifirst', '-I', 'second', '-Ifirst'], 'first/value.h second/only.h', 7),
        (['-Isecond', '-Ifirst'], 'second/value.h second/only.h', 22),
    ):
        flags = ['-nostdinc', *options, '-c', 'src/unit.c']
        run([*hosted, *flags, '--sysroot', 'root', '-MD', '-o', 'c.o'], d)
        assert (d / 'c.d').read_text() == f'c.o: src/unit.c {deps}\n'
        run(['cc', *flags, '-o', 'gcc.o'], d)
        for obj in ('c.o', 'gcc.o'):
            run(['cc', 'driver.c', f'-DEXPECT={expected}', obj, '-o', 'app'], d)
            run(['./app'], d)
    (d / 'src/value.h').write_text('#define VALUE 25\n')
    run([*hosted, '-Ifirst', '-Isecond', '-MMD', '-c', 'src/unit.c', '-o', 'c.o'], d)
    assert (d / 'c.d').read_text() == 'c.o: src/unit.c src/value.h second/only.h\n'

    (d / 'unit.c').write_text('#include <only.h>\nint value(void) { return ONLY; }\n')
    run([*hosted, '--sysroot', 'root', '-c', 'unit.c'], d)
    assert b'included file was not found' in run(
        [*hosted, '--sysroot', 'root', '-nostdinc', '-c', 'unit.c'], d, 1).stderr
    (d / 'unit.c').write_text('#include <stdatomic.h>\nint value(void) { return 5; }\n')
    run([*hosted, '-c', 'unit.c'], d)
    assert b'included file was not found' in run(
        [*hosted, '-nostdinc', '-c', 'unit.c'], d, 1).stderr
    assert b'project-relative' in run([*hosted, '-I../outside', '-c', 'unit.c'], d, 1).stderr
    assert b'one -I directory' in run([compiler, '-Ifirst', '-Isecond', '-c', 'unit.c'], d, 2).stderr
    assert b'too many -I' in run(
        [*hosted, *[f'-Id{i}' for i in range(17)], '-c', 'unit.c'], d, 2).stderr

print('PASS ordered hosted include roots, explicit -nostdinc, GCC link/run, dependencies, and bounded refusal')
