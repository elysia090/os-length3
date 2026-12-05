#!/usr/bin/env python3
"""Check wide physical offsets without raising expanded-output limits."""
import argparse
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--wide', type=Path, required=True)
p.add_argument('--compact', type=Path, required=True)
a = p.parse_args()


def run(argv, directory, status=0):
    result = subprocess.run(list(map(str, argv)), cwd=directory, capture_output=True, timeout=20)
    assert result.returncode == status, (result.args, result.returncode, result.stderr)
    return result


with tempfile.TemporaryDirectory(prefix='cozaic-wide-source-') as work:
    d = Path(work)
    command = ['--target=x86_64-linux-musl', '-I.', '-c', 'unit.c', '-MD']
    # Physical origin is above 20 bits. Many splices within one block
    # also require more bits than the wide offset leaves in one word.
    prefix = b'#define VALUE 11\n/*\n' + b'x' * ((1 << 20) + 125)
    prefix += b'\\\r\n' * 700 + b'*/\n#include "value.h"\n'
    (d / 'value.h').write_text('#define SECOND 4\n')
    (d / 'unit.c').write_bytes(prefix + b'int value(void) { return VALUE + SECOND + __LINE__; }\n')
    run([a.wide.resolve(), *command], d)
    assert (d / 'unit.d').read_text() == 'unit.o: unit.c value.h\n'
    # Logical comments vanish in compiler mode; the recorded origin is
    # still the physical line after the 700 splices.
    (d / 'driver.c').write_text(
        'int value(void); int main(void) { return value() != 720; }\n')
    run(['cc', 'driver.c', 'unit.o', '-o', 'witness'], d)
    run(['./witness'], d)
    old_object = (d / 'unit.o').read_bytes()
    old_dependencies = (d / 'unit.d').read_bytes()
    (d / 'unit.c').write_bytes(prefix + b'int value(void) { return unknown; }\n')
    bad = run([a.wide.resolve(), *command], d, 1)
    assert b'unit.c:705:26:' in bad.stderr, bad.stderr
    assert (d / 'unit.o').read_bytes() == old_object
    assert (d / 'unit.d').read_bytes() == old_dependencies
    small = run([a.compact.resolve(), *command], d, 1)
    assert b'exceeds input capacity' in small.stderr, small.stderr

print('PASS wide physical origin, splice lookup, compact bounds, and retained outputs')
