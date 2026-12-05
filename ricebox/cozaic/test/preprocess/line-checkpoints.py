#!/usr/bin/env python3
"""Check physical line locations after a macro returns from its argument."""
from argparse import ArgumentParser
from pathlib import Path
import subprocess
import tempfile


parser = ArgumentParser(description=__doc__)
parser.add_argument('--compiler', type=Path, required=True)
args = parser.parse_args()
compiler = [args.compiler.resolve(), '--target=x86_64-linux-musl']

# The argument reads physical line 3 before substitution reads line 2.
# The splice starts two bytes before the 4 KiB checkpoint, so seeking back
# from the argument must cross a checkpoint that bisects a transformation.
checkpoint = 4096
head = b'#define SITE(x) (100 * __LINE__ + (x))\n/*'
call = b'*/ _Static_assert(SITE('
source = (head.ljust(checkpoint - 2 - len(call), b' ') + call
          + b'??/\n__LINE__) == 203, "macro location");\n')

with tempfile.TemporaryDirectory(prefix='cozaic-line-checkpoint-') as temporary:
    cwd = Path(temporary)
    (cwd/'unit.c').write_bytes(source)
    expanded = subprocess.check_output([*compiler, '-E', '-P', 'unit.c'], cwd=cwd)
    statement = expanded.split(b'*/', 1)[-1]
    assert b''.join(statement.split()) == (
        b'_Static_assert((100*2+(3))==203,"macrolocation");'), expanded
    subprocess.run([*compiler, '-c', '-MMD', 'unit.c'], cwd=cwd, check=True)
    assert (cwd/'unit.o').read_bytes().startswith(b'\x7fELF')
    assert (cwd/'unit.d').read_bytes() == b'unit.o: unit.c\n'

print('PASS: backward __LINE__ lookup across a 4 KiB checkpoint and splice')
