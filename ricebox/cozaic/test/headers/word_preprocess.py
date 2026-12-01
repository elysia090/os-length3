#!/usr/bin/env python3
"""C1: exact word.h preprocessing; no ordinary C integer-typing expansion."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import subprocess

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--baseline', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
p.add_argument('--tokenizer', type=Path, required=True, help='Clang token dumper for existing preprocessed text')
p.add_argument('--results', type=Path, required=True)
a = p.parse_args()
compiler, baseline, ref, tokenizer, results = (x.resolve() for x in
    (a.compiler, a.baseline, a.reference_root, a.tokenizer, a.results))
results.mkdir(parents=True, exist_ok=True)
target_gcc = ref/'usr/bin/gcc'
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for key in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS', 'MAKEFILES',
            'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(key, None)
restricted = {**env, 'PATH': ''}
cases = []

def run(argv, cwd=None, *, data=None, tool_env=restricted, ok=True):
    r = subprocess.run(argv, cwd=cwd, input=data, env=tool_env, timeout=15, capture_output=True)
    assert (r.returncode == 0) == ok, (argv, r.returncode, r.stderr[:1024])
    return r

version = run([target_gcc, '-dumpfullversion'], tool_env=env).stdout.decode().strip()
target = run([target_gcc, '-dumpmachine'], tool_env=env).stdout.decode().strip()
assert version == '16.2.0' and target.startswith('x86_64-')
gcc = [target_gcc, f'-B{ref}/usr/libexec/gcc/{target}/{version}/', f'-B{ref}/usr/bin/',
       '-std=c17', '-pedantic-errors']
flags = ['-E', '-P']

def files(name, inputs):
    folder = results/name
    folder.mkdir(exist_ok=True)
    for k, v in inputs.items():
        path = folder/k
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(v)
    return folder

def tokens(cpp, cwd):
    (cwd/'tokens.i').write_bytes(cpp)
    r = run([tokenizer, '-fsyntax-only', '-x', 'cpp-output', '-Xclang', '-dump-tokens',
             'tokens.i'], cwd, tool_env=env)
    lines = r.stderr.splitlines()
    assert all(b'\tLoc=<' in s for s in lines)
    return [s.split(b'\t', 1)[0] for s in lines if not s.startswith(b'eof ')]

def accepted(name, inputs, *, pp=True, legacy=False, no_lf=False):
    cwd = files(name, inputs)
    r = run([compiler, *flags, 'unit.c'], cwd)
    assert not r.stderr
    if legacy:
        old = run([baseline, *flags, 'unit.c'], cwd)
        assert (r.stdout, r.stderr) == (old.stdout, old.stderr)
    if pp:
        ref_out = run([*gcc, *flags, 'unit.c'], cwd, tool_env=env)
        assert not ref_out.stderr
        assert tokens(r.stdout, cwd) == tokens(ref_out.stdout, cwd)
    worker_pp = r.stdout[:-1] if no_lf else r.stdout
    (cwd/'word.i').write_bytes(worker_pp)
    case = dict(name=name, inputs=list(inputs), pp='word.i')
    cases.append(case)
    return cwd, case, r.stdout

def rejected(name, inputs, line, col, reason, *, phase='pp', old=False, file='unit.c'):
    cwd = files(name, inputs)
    (cwd/'old.o').write_bytes(b'prior object')
    (cwd/'old.d').write_bytes(b'prior dependencies')
    argv = ['-c', 'unit.c', '-o', 'old.o', '-MMD']
    r = run([compiler, *argv], cwd, ok=False)
    expected = f'{file}:{line}:{col}: error: {reason}\n'.encode()
    assert r.stderr == expected and not r.stdout, (name, r.stderr)
    if phase == 'pp':
        r = run([compiler, *flags, 'unit.c'], cwd, ok=False)
        assert r.stderr == expected and not r.stdout
    if old:
        other = run([baseline, *argv], cwd, ok=False)
        assert other.stderr == expected and not other.stdout
    assert (cwd/'old.o').read_bytes() == b'prior object'
    assert (cwd/'old.d').read_bytes() == b'prior dependencies'
    cases.append(dict(name=name, inputs=list(inputs), phase=phase,
                      error=dict(file=file, line=line, column=col, reason=reason)))

header = (Path(__file__).resolve().parents[3]/'toolchain/word.h').read_bytes()
assert hashlib.sha256(header).hexdigest() == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
spelling = b'0x0101010101010101ull'
cwd, word, out = accepted('word', {'unit.c': b'#include "word.h"\n', 'word.h': header})
plain = run([compiler, *flags, '-x', 'c', '-'], cwd, data=header)
ref_text = run([*gcc, *flags, '-x', 'c', '-'], cwd, data=header, tool_env=env)
vector = tokens(out, cwd)
assert tokens(plain.stdout, cwd) == tokens(ref_text.stdout, cwd) == vector
assert len(vector) == 874 and vector.count(b"numeric_constant '"+spelling+b"'") == 5
old = run([baseline, *flags, 'unit.c'], cwd, ok=False)
assert not old.stdout and old.stderr.startswith(b'word.h:23:14: error:')
for args in (['word.h'], ['-x', 'c', 'word.h']):
    x, y = (run([e, *flags, *args], cwd, ok=False) for e in (baseline, compiler))
    assert x.returncode == y.returncode == 2 and x.stderr == y.stderr and not (x.stdout or y.stdout)
use = header.index(b' * ONES')+3
place = dict(file='word.h', line=header[:use].count(b'\n')+1, column=use-header.rfind(b'\n', 0, use))
word['locate'] = [out.index(spelling), out.index(spelling)+len(spelling)-1]
word['locations'] = [place, place]

# Same virtual names, exact retained length and spelling offset. Spelling
# changes independently of the borrowed extent, then the definition goes.
definition = b'#define ONES '+spelling
replacement = b'0x0201010101010101ull'
assert header.count(definition) == 1 and len(spelling) == len(replacement)
edited = header.replace(definition, b'#define ONES '+replacement, 1)
undefined = header.replace(definition, b' '*len(definition), 1)
assert len(header) == len(edited) == len(undefined)
for name, content, token in (
    ('word-edited', edited, b"numeric_constant '"+replacement+b"'"),
    ('word-undefined', undefined, b"identifier 'ONES'"),
):
    w, case, text = accepted(name, {'unit.c': b'#include "word.h"\n', 'word.h': content})
    vec = tokens(text, w)
    assert len(vec) == 874 and vec.count(token) == 5
    assert b"numeric_constant '"+spelling+b"'" not in vec
    if name == 'word-edited':
        case['locate'] = [text.index(replacement), text.index(replacement)+len(replacement)-1]
        case['locations'] = [place, place]

for u in (b'u', b'U'):
    for long_ in (b'll', b'LL'):
        for suffix in (u+long_, long_+u):
            number = b'0X01aBcD'+suffix
            accepted('suffix-'+suffix.decode(), {'unit.c': b'#define V '+number+b'\nV\n'})

accepted('rescan', {'unit.c': b'''#define DUMMY 6
#define LATE MID
#define MID V
#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define CAT(a,b) a ## b
#define FORWARD_CAT(a,b) CAT(a,b)
#define PASS(x) x
#include "local/first.h"
#undef DUMMY
#include "local/second.h"
V LATE PASS(LATE)
RAW(V) FORWARD(LATE)
CAT(prefix_,V) FORWARD_CAT(prefix_,LATE)
#undef V
#define V 0x01llU
LATE FORWARD(LATE) FORWARD_CAT(prefix_,LATE)
''', 'local/first.h': b'#include "deep/number.h"\n',
    'local/deep/number.h': b'#define V '+spelling+b' /* kept */\n',
    'local/second.h': b'#define V '+spelling+b'\n'})

logical = b'''#define V 0xFFFFFFFFFFFFFFFFLLU
#define A V
#if V == 0xffffffffffffffffull && A == 0xFFFFFFFFFFFFFFFFuLL && A > 0
int value(void) { return 7; }
#else
int value(void) { return 9; }
#endif
'''
cwd, check, _ = accepted('condition', {'unit.c': logical})
(cwd/'plain.c').write_text('int value(void) { return 7; }\n')
run([baseline, '-c', 'plain.c', '-o', 'plain.o'], cwd)
run([compiler, '-c', 'unit.c', '-o', 'condition.o', '-MMD'], cwd)
assert (cwd/'condition.o').read_bytes() == (cwd/'plain.o').read_bytes()
assert (cwd/'condition.d').read_bytes() == b'condition.o: unit.c\n'
check['object'] = 'condition.o'
accepted('fresh', {'unit.c': b'V LATE A\n'}, legacy=True)
accepted('compact', {'unit.c': b'#define N 0X12u\n#define A N\n#define G (-0x1E - 0x2)\nN A G\n'}, legacy=True)
w, _, boundary = accepted('legacy-hex-boundary',
    {'unit.c': b'#define N 0xE\nN+12\n0xE+12\n'}, legacy=True)
assert tokens(boundary, w) == [b"numeric_constant '0xE'", b"plus '+'",
                              b"numeric_constant '12'", b"numeric_constant '0xE+12'"]

for flags_ in (['-DN=0x1ull'], ['-DN=31u']):
    want = flags_[0].endswith('31u')
    args = [*flags, *flags_, '-x', 'c', '-']
    x, y = (run([e, *args], cwd, data=b'N\n', ok=want) for e in (baseline, compiler))
    assert (x.returncode, x.stdout, x.stderr) == (y.returncode, y.stdout, y.stderr)

reason = 'macro value must be a single integer or identifier token, or empty'
for name, token in (
    ('long-rank-only', b'0x1LL'), ('mixed-rank', b'0x1uLl'), ('overlong', b'0x10101010101010101ull'),
    ('duplicate-u', b'0x1LLUu'), ('decimal-rank', b'1ull'), ('trailing-id', spelling+b'X'),
    ('trailing-digit', spelling+b'0'), ('trailing-dot', spelling+b'.0'), ('joined-exponent', b'0x1e+1ull'), ('legacy-joined-exponent', b'0xE+12'), ('no-hex-digits', b'0xull'),
    ('old-long-inline', b'0x1010101010101010u'),
):
    rejected(name, {'unit.c': b'#define V '+token+b'\nV\n'}, 1, 11, reason, old=True)
rejected('changed-spelling', {'unit.c': b'#define N 0x01ull\n#define N 0x1ull\n'},
         2, 9, 'conflicting macro definition')
rejected('cross-file-case', {'unit.c': b'#include "first.h"\n#include "second.h"\n',
         'first.h': b'#define V '+spelling+b'\n', 'second.h': b'#define V '+spelling.upper()+b'\n'},
         1, 9, 'conflicting macro definition', file='second.h')
# This reject deliberately leaves a following 'X' in the same raw offset of
# the reused Worker; the next shorter file's lexical window must not read it.
frame = {'unit.c': b'#include "h.h"\nV\n', 'h.h': b'#define V '+spelling}
rejected('frame-tail-reject', {**frame, 'h.h': frame['h.h']+b'X'}, 1, 11, reason, file='h.h')
accepted('frame-exact-eof', frame)
full = b''.join(f'#define P{i} {i}\n'.encode() for i in range(255)) + b'#define V '+spelling+b'\n'
accepted('redefine-at-cap', {'unit.c': full+b'#include "same.h"\n#undef P0\n#define A V\nA\n',
         'same.h': b'#define V '+spelling+b'\n'})
rejected('new-slot-at-cap', {'unit.c': full+b'#define V '+spelling+b'\n#define EXTRA 1\n'},
         258, 9, 'too many object-like macros')

rejected('group-is-unchanged', {'unit.c': b'#define N (0x1ull)\nN\n'}, 1, 11,
         'grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement', old=True)
bad_raw = b'#define V '+spelling+b'\n' + b'\x00\n'
rejected('raw-error-first', {'unit.c': bad_raw}, 2, 1, 'source must be non-NUL ASCII', old=True)

size = 128*1024
prefix = b'#include "h.h"\n'
hdr = {'h.h': b'#define V '+spelling+b'\n'}
padding = size-2-len(spelling)
_, _, dense = accepted('cap-fit', {'unit.c': prefix+b' '*padding+b'V', **hdr}, no_lf=True)
assert dense == b'\n\n'+b' '*padding+spelling+b'\n'
rejected('cap-over', {'unit.c': prefix+b' '*(padding+1)+b'V', **hdr}, 2, padding+2,
         'expanded source exceeds 128 KiB')

# Phase 7 is deliberately not widened. Use incumbent direct spelling to
# anchor the diagnostic, then the new macro path to prove caller provenance.
cwd = files('ordinary-probe', {'unit.c': b'int f(void){return '+spelling+b';}\n'})
old = run([baseline, '-c', 'unit.c'], cwd, ok=False)
msg = old.stderr.decode().split(': error: ', 1)[1].strip()
rejected('ordinary-type-unchanged', {'unit.c': b'#define V '+spelling+b'\nint f(void){return V;}\n'},
         2, 20, msg, phase='object')

(results/'manifest.json').write_text(json.dumps(cases, indent=2)+'\n')
print(f'Pinned GCC {version}: unchanged word.h 874 tokens, 5 exact ONES uses, {len(cases)} native/Worker cases')
