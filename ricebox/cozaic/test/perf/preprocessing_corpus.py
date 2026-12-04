#!/usr/bin/env python3
"""Collect the pinned inputs and scaling controls for the preprocessing benchmark."""

import argparse
from pathlib import Path
import shutil

parser = argparse.ArgumentParser(description=__doc__)
for option in ('reference-root', 'cpp-artifacts', 'out'):
    parser.add_argument('--'+option, type=Path, required=True)
args = parser.parse_args()
test = Path(__file__).resolve().parents[1]
ricebox = test.parents[1]
system = args.reference_root/'usr/include'
args.out.mkdir(parents=True, exist_ok=True)

for name, source in {
    'small': test/'headers/fixture/other.c',
    'stack': test/'abi/stack/stack.c',
    'word': ricebox/'toolchain/word.h',
    'features': system/'features.h',
    'errno_numbers': system/'bits/errno.h',
    'expansion': args.cpp_artifacts/'replacement-stream/unit.c',
    'undef': args.cpp_artifacts/'paste-and-released-plans/unit.c',
}.items():
    shutil.copyfile(source, args.out/(name+'.c'))

collision_source = ''.join(f'#define SAME_PREFIX_{i:03d} {i}\n' for i in range(256))
collision_source += 'SAME_PREFIX_255 SAME_PREFIX_000 SAME_PREFIX_399 SAME_PREFIX_131\n'*256
(args.out/'collision_prefix.c').write_text(collision_source)
for count in (256, 512, 1024):
    (args.out/f'line_{count}.c').write_text(
        ''.join(f'unsigned line_{i} = __LINE__;\n' for i in range(count)))
(args.out/'line_mapped.c').write_bytes(
    b'#define L(x) __LINE__ x __LINE__\r\n#line 3000 "mapped.c"\r\n'
    + b'/* pad */ L(??/\r\n __LI??/\r\nNE__) \r\n'*512)
