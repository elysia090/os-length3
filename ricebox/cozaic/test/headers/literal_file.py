#!/usr/bin/env python3
"""Literal spans vs edits, source offsets, and pinned GCC at the real CLI."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
p.add_argument('--baseline', type=Path, help='also compare unmodified Cozaic byte for byte')
a = p.parse_args()
cozaic = str(a.compiler.resolve())
baseline = str(a.baseline.resolve()) if a.baseline else None
root = a.reference_root.resolve()
gcc = str(root/'usr/bin/gcc')
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(k, None)


def run(cmd, cwd=None, *, accepted=True, path=None):
    r = subprocess.run(cmd, cwd=cwd, env=env if path is None else {**env, 'PATH': path},
                       timeout=10, capture_output=True)
    assert (r.returncode == 0) == accepted, (cmd, r.returncode, r.stdout, r.stderr)
    return r


version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
assert version == '16.2.0', version
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
oracle = os.environ.get('CC_ORACLE', 'cc')
CAP = 128 * 1024
plain = b"int fixture(void) { // literal line comment\r\n    return 7 / 1 + ('/' - 47);\r\n}"
nest = b'#include "part/outer.h"\nint fixture(void) { return local(); }\n'
repeat = b'int fixture(void) { return 3\n#include "part/plus.h"\n#include "part/plus.h"\n; }\n'
cases = (
    ('plain', {'unit.c': plain}, [], 7, plain + b'\n', b'unit.c'),
    ('nested', {'unit.c': nest, 'part/outer.h': b'#include "leaf.h"\n',
                'part/leaf.h': b'int local(void) { return 3; }'}, [], 3,
     b'\n\nint local(void) { return 3; }\nint fixture(void) { return local(); }\n',
     b'unit.c part/outer.h part/leaf.h'),
    ('repeated', {'unit.c': repeat, 'part/plus.h': b'+ 2'}, [], 7,
     b'int fixture(void) { return 3\n\n+ 2\n\n+ 2\n; }\n', b'unit.c part/plus.h'),
    ('predefine', {'unit.c': b'int fixture(void) { return VALUE; }\n'}, ['-DVALUE=23'], 23,
     b'int fixture(void) { return 23; }\n', b'unit.c'),
    ('commented-directive',
     {'unit.c': b'/*\n#define VALUE 2\n*/\n#define VALUE 11\nint fixture(void) { return VALUE; }\n'},
     [], 11, b'/*\n#define VALUE 2\n*/\n\nint fixture(void) { return 11; }\n', b'unit.c'),
)


def write(d, files):
    d.mkdir()
    for name, data in files.items():
        f = d/name
        f.parent.mkdir(exist_ok=True)
        f.write_bytes(data)


def compare_pre(d, flags, expected):
    args = [*flags, '-E', '-P', 'unit.c']
    r = run([cozaic, *args], d, path='')
    assert r.stdout == expected, (d.name, r.stdout[:256], expected[:256])
    if baseline:
        old = run([baseline, *args], d, path='')
        assert (r.stdout, r.stderr) == (old.stdout, old.stderr), d.name


with tempfile.TemporaryDirectory(prefix='cozaic-literal-') as t:
    t = Path(t)
    for name, files, flags, want, text, deps in cases:
        d = t/name
        write(d, files)
        compare_pre(d, flags, text)
        (d/'oracle.c').write_text(f'int fixture(void); int main(void) {{ return fixture() != {want}; }}\n')
        obj_args = [*flags, '-c', 'unit.c', '-o', 'unit.o', '-MMD']
        run([cozaic, *obj_args], d, path='')
        assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
        data = (d/'unit.o').read_bytes()
        if baseline:
            run([baseline, *obj_args], d, path='')
            assert (d/'unit.o').read_bytes() == data, name
            assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
        for comp in ([cozaic], gcc):
            run([*comp, *obj_args], d)
            assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
            run([oracle, 'oracle.c', 'unit.o', '-o', 'check'], d)
            run(['./check'], d)

    # Empty roots/headers, exact capacity with and without an include,
    # and synthetic final LF in the included frame.
    for i, (files, expected) in enumerate((
        ({'unit.c': b''}, b''),
        ({'unit.c': b' ' * CAP}, b' ' * CAP + b'\n'),
        ({'unit.c': b'#include "empty.h"\n', 'empty.h': b''}, b'\n'),
        ({'unit.c': b'#include "large.h"\n', 'large.h': b' ' * (CAP-2) + b'\n'},
         b'\n' + b' ' * (CAP-2) + b'\n'),
    )):
        d = t/f'edge-{i}'
        write(d, files)
        compare_pre(d, [], expected)

    # Raw validation still precedes requesting includes. Offsets in
    # original root/headers are independent of the appended range size.
    failures = (
        ({'unit.c': b'#include "missing.h"\n \0\n'},
         b'unit.c:2:2: error: source must be non-NUL ASCII'),
        ({'unit.c': b'// \x80\n'}, b'unit.c:1:4: error: source must be non-NUL ASCII'),
        ({'unit.c': b'ok\rbad\n'}, b'unit.c:1:3: error: only LF or CRLF'),
        ({'unit.c': b'int ignored\\ \t\nx;\n'}, b'unit.c:1:12: error: line splicing'),
        ({'unit.c': b'// xx??/ trailing\n'}, b'unit.c:1:6: error: trigraph sequences'),
        ({'unit.c': b'// comment\n/* never closed'}, b': error: unterminated block comment'),
        ({'unit.c': b'// keep\r\n   long not_allowed;\r\n'},
         b'unit.c:2:4: error: C keyword outside the implemented grammar'),
        ({'unit.c': b'#include "part/diag.h"\n', 'part/diag.h': b'// header\n   long nope;\n'},
         b'part/diag.h:2:4: error: C keyword outside the implemented grammar'),
        ({'unit.c': b'#include "large.h"\n', 'large.h': b'  \n' + b' ' * (CAP-3)},
         b'large.h:2:1: error: expanded source exceeds 128 KiB'),
        ({'unit.c': b'#pragma once\n' * 4095 + b'#include "plus.h"\n', 'plus.h': b'+ 2'},
         b'plus.h:1:1: error: too many source locations'),
    )
    for i, (files, reason) in enumerate(failures):
        d = t/f'error-{i}'
        write(d, files)
        cmd = ['-c', 'unit.c', '-o', 'keep.o', '-MMD']
        (d/'keep.o').write_bytes(b'OLD-OBJ')
        (d/'keep.d').write_bytes(b'OLD-DEP')
        r = run([cozaic, *cmd], d, accepted=False, path='')
        assert not r.stdout and reason in r.stderr, (i, r)
        if baseline:
            old = run([baseline, *cmd], d, accepted=False, path='')
            assert (r.returncode, r.stderr) == (old.returncode, old.stderr), (i,r,old)
        assert (d/'keep.o').read_bytes() == b'OLD-OBJ'
        assert (d/'keep.d').read_bytes() == b'OLD-DEP'

print('PASS: literal root/headers; active predefines and multiline directives; '
      'GCC 16.2 mixed links and dependency parity; exact bytes, error order and locations')
