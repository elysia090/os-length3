#!/usr/bin/env python3
"""File identity collisions, admission order, and dependency ordinals."""
import argparse
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--compiler', required=True, type=Path)
args = parser.parse_args()
compiler = args.compiler.resolve()


def run(*argv, cwd, status=0):
    result = subprocess.run(argv, cwd=cwd, capture_output=True, timeout=10)
    assert result.returncode == status, (argv, result.returncode, result.stderr)
    return result


with tempfile.TemporaryDirectory(prefix='cozaic-file-index-') as work:
    work = Path(work)
    def compile(*argv, status=0):
        return run(compiler, '--target=x86_64-linux-musl', *argv, cwd=work, status=status)

    # Distinct same-length spellings with the same 32-bit path hash.
    headers = ['owrzgmss.h', 'apvrkeix.h'] + [f'h{i:02}.h' for i in range(60)]
    (work / headers[0]).write_text('#pragma once\n#define X 5\n')
    (work / headers[1]).write_text('#pragma once\n#define Y 6\n')
    for name in headers[2:]:
        (work / name).write_text('')
    includes = ''.join(f'#include "{name}"\n' for name in headers)
    (work / 'unit.c').write_text(
        '#include <stdatomic.h>\n' + includes +
        f'#include "{headers[1]}"\n#include "{headers[0]}"\n'
        'int value(void) { return kill_dependency(X + Y); }\n')
    expected = 'unit.o: unit.c ' + ' '.join(headers) + '\n'
    for mode in ('-MD', '-MMD'):
        compile(mode, '-c', 'unit.c')
        assert (work / 'unit.d').read_text() == expected
    (work / 'driver.c').write_text(
        'int value(void); int main(void) { return value() != 11; }\n')
    run('cc', 'driver.c', 'unit.o', '-o', 'driver', cwd=work)
    run('./driver', cwd=work)

    # A new file at capacity is a refusal; it must not alter prior output.
    old_object = (work / 'unit.o').read_bytes()
    old_dependencies = (work / 'unit.d').read_bytes()
    (work / 'new.h').write_text('')
    with (work / 'unit.c').open('a') as source:
        source.write('#include "new.h"\n')
    assert b'too many included files' in compile('-MMD', '-c', 'unit.c', status=1).stderr
    assert (work / 'unit.o').read_bytes() == old_object
    assert (work / 'unit.d').read_bytes() == old_dependencies

print('PASS full file table, name collision, mixed dependency order, and retained outputs')
