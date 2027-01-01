#!/usr/bin/env python3
"""Preprocess every header of a reference root, and compare the tokens with
those of the root's own GCC given the macros that Cozaic predefines. Only the
named reasons may refuse a header."""
import argparse
import collections
import concurrent.futures
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/'random'))
from directives import first_difference, tokens

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--large', type=Path, required=True, help='compiler of the large profile, which has room for all')
parser.add_argument('--reference-root', type=Path, required=True)
options = parser.parse_args()
compiler, root = options.large.resolve(), options.reference_root.resolve()
gcc = root/'usr/bin/gcc'
target = subprocess.run([gcc, '-dumpmachine'], capture_output=True, text=True, check=True).stdout.strip()
programs = next((root/'usr/libexec/gcc'/target).iterdir())
seeds = re.findall(r'SEED\("(\w+)","((?:\\.|[^"\\])*)"\)', (HERE.parents[1]/'src/preprocess/preprocess.c').read_text())
own = ('__STDC__', '__STDC_HOSTED__', '__STDC_VERSION__', '__STDC_UTF_16__', '__STDC_UTF_32__', '__DATE__', '__TIME__')
reference = [gcc, f'-B{programs}/', f'-B{root}/usr/bin/', '-std=c17', '-w', '-undef', '-nostdinc', '-isystem', 'root/usr/include',
             *(f'-D{name}=' + text.replace('\\"', '"') for name, text in seeds if name not in own)]
REASONS = ("pragmas that change a record's layout", 'GNU comma-swallow token pasting',
           'too many included files',  # OpenSSL's take more than 64.
           'unexpected conditional expression token')  # A call of __has_builtin, which Cozaic does not define.
ours = [compiler, '--sysroot', 'root', '--target=x86_64-linux-musl']


def compare(header):
    unit = header.replace('/', '-') + '.c'
    (work/unit).write_text(f'#include <{header}>\n')
    wanted, given = (subprocess.run([*head, '-E', '-P', unit], cwd=work, capture_output=True, text=True, errors='replace',
                                    timeout=60) for head in (reference, ours))
    if given.returncode not in (0, 1): return 'crashed', str(given.returncode)
    if wanted.returncode: return ('refused by both', '') if given.returncode else ('accepted', wanted.stderr)
    if given.returncode: return 'refused' if any(why in given.stderr for why in REASONS) else 'out of room', given.stderr
    a, b = (tokens(re.sub(r'(?m)^ *# *pragma.*$', '', p.stdout)) for p in (wanted, given))
    return ('same', '') if a == b else ('different', first_difference(a, b))


headers = sorted(str(p.relative_to(root/'usr/include')) for p in (root/'usr/include').rglob('*.h'))
tally = collections.Counter()
# Cozaic reads no file through a link or outside its directory.
with tempfile.TemporaryDirectory(prefix='cozaic-headers-') as work, concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
    work = Path(work)
    for header in headers:
        copy = work/'root/usr/include'/header
        copy.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root/'usr/include'/header, copy)
    for header, (outcome, detail) in zip(headers, pool.map(compare, headers)):
        tally[outcome] += 1
        if outcome not in ('same', 'refused by both'): print(f'{header}: {outcome}: {detail.strip()[:300]}')
print(', '.join(f'{count} {outcome}' for outcome, count in sorted(tally.items())))
sys.exit(sum(tally[outcome] for outcome in ('same', 'refused by both', 'refused')) != len(headers) or not tally['same'])
