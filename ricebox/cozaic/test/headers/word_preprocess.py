#!/usr/bin/env python3
"""Exact borrowed source numbers; no ordinary C integer-typing expansion."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import subprocess

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--baseline', type=Path, required=True)
p.add_argument('--long-baseline', type=Path, help='also test single L against the pre-L CLI')
p.add_argument('--ll-baseline', type=Path, help='also test bare LL against its exact predecessor')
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
       '-std=c11', '-pedantic-errors']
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

def accepted(name, inputs, *, pp=True, legacy=False, no_lf=False, include=(), previous=baseline):
    cwd = files(name, inputs)
    args = [*flags, *include, 'unit.c']
    r = run([compiler, *args], cwd)
    assert not r.stderr
    if legacy:
        old = run([previous, *args], cwd)
        assert (r.stdout, r.stderr) == (old.stdout, old.stderr)
    if pp:
        ref_out = run([*gcc, '-nostdinc', *args], cwd, tool_env=env)
        assert not ref_out.stderr
        assert tokens(r.stdout, cwd) == tokens(ref_out.stdout, cwd)
    worker_pp = r.stdout[:-1] if no_lf else r.stdout
    (cwd/'word.i').write_bytes(worker_pp)
    case = dict(name=name, inputs=list(inputs), pp='word.i')
    if include:
        case['includeRoot'] = include[1]
    cases.append(case)
    return cwd, case, r.stdout

def rejected(name, inputs, line, col, reason, *, phase='pp', old=False, file='unit.c',
             include=(), previous=baseline):
    cwd = files(name, inputs)
    (cwd/'old.o').write_bytes(b'prior object')
    (cwd/'old.d').write_bytes(b'prior dependencies')
    argv = [*include, '-c', 'unit.c', '-o', 'old.o', '-MMD']
    r = run([compiler, *argv], cwd, ok=False)
    expected = f'{file}:{line}:{col}: error: {reason}\n'.encode()
    assert r.stderr == expected and not r.stdout, (name, r.stderr)
    if phase == 'pp':
        r = run([compiler, *flags, *include, 'unit.c'], cwd, ok=False)
        assert r.stderr == expected and not r.stdout
    if old:
        other = run([previous, *argv], cwd, ok=False)
        assert other.stderr == expected and not other.stdout
    assert (cwd/'old.o').read_bytes() == b'prior object'
    assert (cwd/'old.d').read_bytes() == b'prior dependencies'
    case = dict(name=name, inputs=list(inputs), phase=phase,
                error=dict(file=file, line=line, column=col, reason=reason))
    if include:
        case['includeRoot'] = include[1]
    cases.append(case)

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
    ('repeated-long-rank', b'0x1LLL'), ('mixed-rank', b'0x1uLl'), ('overlong', b'0x10101010101010101ull'),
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

# The historical pre-ULL compiler still refuses the direct ordinary
# spelling. The current lexer gets the same token by either ingress.
cwd = files('ordinary-probe', {'unit.c': b'int f(void){return '+spelling+b';}\n'})
before = run([baseline, '-c', 'unit.c'], cwd, ok=False)
assert before.stderr == b'unit.c:1:20: error: integer literal outside 32-bit subset\n'
run([compiler, '-c', 'unit.c'], cwd)
w, row, text = accepted('ordinary-ull-codegen',
                       {'unit.c': b'#define V '+spelling+b'\nint f(void){return V;}\n'})
run([compiler, '-c', 'unit.c'], w)
assert (w/'unit.o').read_bytes() == (cwd/'unit.o').read_bytes()
offset = text.index(spelling)
row.update(object='unit.o', locate=[offset, offset+len(spelling)-1],
           locations=[dict(file='unit.c', line=2, column=20)]*2)

def single_long(previous):
    """The pinned alltypes.h spelling and the existing consumers of that byte span."""
    includes = ('-I', 'inc')
    path = 'inc/bits/alltypes.h'
    alltypes = (ref/'usr/include/bits/alltypes.h').read_bytes()
    assert hashlib.sha256(alltypes).hexdigest() == 'a8990c268ef62ec2e6963e757a0efad856ed4fd3611f6c28e7df17962697cc4c'
    low, high = b'0x7fffffffffffffffL', b'0x8000000000000000L'
    directive = b'#define __LONG_MAX '+low
    assert alltypes.count(directive) == 1 and len(low) == len(high)
    removed = alltypes.replace(directive, b' '*len(directive))
    edited = alltypes.replace(directive, b'#define __LONG_MAX '+high)
    # Replace the unused directive in the direct-token control without
    # changing its contribution to dense PP output. ULL is not a type oracle.
    direct_header = alltypes.replace(low,b'0x7fffffffffffffULL')
    assert alltypes.count(low) == 1 and len(removed) == len(edited) == len(direct_header) == len(alltypes)
    stdint = (ref/'usr/include/stdint.h').read_bytes()
    requests = b''.join(stdint.splitlines(keepends=True)[3:18])
    assert sum(l.startswith(b'#define __NEED_') for l in requests.splitlines()) == 12
    entry = b'#include <bits/alltypes.h>\n'

    def check(name, fs, **kw):
        return accepted('hex-l-'+name, fs, include=includes, previous=previous, **kw)

    def reject(name, fs, line, col, why, **kw):
        return rejected('hex-l-'+name, fs, line, col, why, include=includes, previous=previous, **kw)

    def source_site(case, text, fs, file, source, output):
        at = fs[file].index(source)
        start = text.index(output)
        loc = dict(file=file,line=fs[file][:at].count(b'\n')+1,
                   column=at-fs[file].rfind(b'\n',0,at))
        case.update(locate=[start,start+len(output)-1], locations=[loc,loc])

    for label, preamble, want in [('no-need', b'', (17,1)), ('stdint-requests', requests, (76,60))]:
        unit = preamble+entry+b'#include <bits/stdint.h>\nINTPTR_MAX\n'
        w, _, actual = check(label, {'unit.c': unit, path: alltypes,
                                    'inc/bits/stdint.h': (ref/'usr/include/bits/stdint.h').read_bytes()})
        vec = tokens(actual,w)
        assert len(vec) == want[0] and vec[-1] == b"identifier 'INT64_MAX'"
        assert (b"identifier 'int64_t'" in vec) == bool(preamble)
        before = run([previous,*flags,*includes,'unit.c'],w,ok=False)
        assert not before.stdout and before.stderr == f'{path}:6:20: error: {reason}\n'.encode()
        unit = preamble+entry+b'__LONG_MAX\n'
        fs = {'unit.c': unit, path: alltypes}
        w, row, actual = check(label+'-spelling', fs)
        assert len(tokens(actual,w)) == want[1]
        source_site(row,actual,fs,'unit.c',b'__LONG_MAX',low)
        direct = files('direct-'+label, {'unit.c':preamble+entry+low+b'\n', path:direct_header})
        assert actual == run([previous,*flags,*includes,'unit.c'],direct).stdout
        # The header has not become a named source option.
        for opt in ([], ['-x','c']):
            args = [*flags,*opt,path]
            x,y = (run([exe,*args],w,ok=False) for exe in (previous,compiler))
            assert x.returncode == y.returncode == 2 and x.stderr == y.stderr and not (x.stdout or y.stdout)

    aliased = b'''#define PAD 7
#define N MID
#define MID __LONG_MAX
#define RAW(x) #x
#define FWD(x) RAW(x)
#define CAT(a,b) a ## b
#define JOIN(a,b) CAT(a,b)
#include "bridge/wrap.h"
#undef PAD
#include "same.h"
#if defined(N) && defined(__LONG_MAX)
N __LONG_MAX
RAW(N) FWD(N)
CAT(pre_,N) JOIN(pre_,N)
#endif
'''
    # Scope and storage come from another physical frame, and #undef
    # relocates the newly borrowed last live macro into PAD's slot.
    header = b'#define __LONG_MAX '+low+b' /* retained */\n'
    fs = {'unit.c':aliased, 'bridge/wrap.h':b'#include "deep/value.h"\n',
          'bridge/deep/value.h':header, 'same.h':b'#define __LONG_MAX '+low+b'\n'}
    for ending in (b'\n',b'\r\n'):
        k = 'lf' if ending == b'\n' else 'crlf'
        phys = {p:x.replace(b'\n',ending) for p,x in fs.items()}
        w,row,actual = check('alias-'+k,phys)
        assert actual.count(low) == 4 and b'"N" "'+low+b'"' in actual
        assert b'pre_N pre_'+low in actual
        source_site(row,actual,phys,'unit.c',b'N __LONG_MAX',low)
        reject('case-conflict-'+k, {**phys,'same.h':b'#define __LONG_MAX '+low[:-1]+b'l'+ending},
               1,9,'conflicting macro definition',file='same.h')

    # Reaching the same use-site integer parser is not installing a new
    # type: unsuffixed-in-U high hexadecimal bits remain uintmax_t here.
    evaluate = b'''#if ~LO < 0 && -1 < LO
2
#else
1
#endif
#if ~HI < 0 || -1 < HI
7
#else
8
#endif
'''
    w,_,actual = check('condition-use',{'unit.c':b'#define HI '+high+b'\n#define LO '+low+b'\n'+evaluate})
    direct = files('direct-condition-use',{'unit.c':evaluate.replace(b'LO',low).replace(b'HI',high)})
    direct_text = run([previous,*flags,'unit.c'],direct).stdout
    assert actual.split() == direct_text.split() == [b'2',b'8']

    for label,token in [
        ('lower',b'0x1l'),('upper',b'0X1L'),('leading16',b'0x0000000000000001L'),
        ('max',b'0xffffffffffffffffL'),('legacy-ull',b'0x12345678uLL'),
        ('legacy-llu',b'0XABCDEF255LLu'),('compact',b'0x0eU'),
    ]:
        _,_,text = check(label, {'unit.c':b'#define T '+token+b'\nT\n'},
                         legacy=label.startswith('legacy-') or label=='compact')
        assert text.strip() == token
    # At E the sign continues the pp-number. At L it is a
    # separate token, but neither spelling is one supported integer.
    for label,token in [
        ('above-width',b'0x00000000000000001L'),('no-digits',b'0xL'),('adj-name',b'0x1Lfoo'),
        ('adj-digit',b'0x1L0'),('adj-dot',b'0x1L.'),('unsigned-first',b'0x1uL'),
        ('unsigned-last',b'0x1LU'),('ll-repeat',b'0x1llL'),('mixed-ll',b'0x1Ll'),
        ('decimal',b'12L'),('octal',b'012L'),('legacy-exponent',b'0xE+12'),('last-e',b'0xEL+12'),
    ]:
        reject(label,{'unit.c':b'#define T '+token+b'\nT\n'},1,11,reason,old=True)
    for k,token in [('plain',b'(0x1L)'),('rhs',b'(-1-0x1L)')]:
        reject('group-'+k,{'unit.c':b'#define T '+token+b'\n'},1,11,
               'grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement',old=True)
    reject('splice',{'unit.c':b'#define T 0x123'+b'\\\nL\nT\n'},1,16,
           'line splicing is supported only in #if or #elif expressions',old=True)
    reject('closing-line-token',{'unit.c':b'#define T '+low+b' /* x\n*/ extra\n'},2,4,reason)
    for exe in (previous, compiler):
        opt = run([exe,*flags,'-DT=0x1L','-x','c','-'],data=b'T\n',ok=False)
        assert opt.returncode == 1 and not opt.stdout
        assert opt.stderr == b'-:1:1: error: macro value must be a single integer token or empty\n'

    cap_header = b'#define N '+low
    frame = {'unit.c':b'#include "h.h"\nN\n','h.h':cap_header}
    reject('past-frame', {**frame,'h.h':cap_header+b'x'},1,11,reason,file='h.h',old=True)
    check('exact-frame',frame)
    dense = b''.join(f'#define P{i} {i}\n'.encode() for i in range(255))+cap_header+b'\n'
    check('equal-at-cap', {'unit.c':dense+b'#include "h.h"\n#undef P0\n#define F N\nF\n',
                           'h.h':cap_header+b'\n'})
    reject('new-at-cap',{'unit.c':dense+b'#define N '+low+b'\n#define NEXT 7\n'},258,9,
           'too many object-like macros')
    near = 128*1024-2-len(low)
    unit = b'#include "h.h"\n'+b' '*near
    _,_,text=check('dense-fit',{'unit.c':unit+b'N','h.h':cap_header+b'\n'},no_lf=True)
    assert text == b'\n\n'+b' '*near+low+b'\n'
    reject('dense-over',{'unit.c':unit+b' N','h.h':cap_header+b'\n'},2,near+2,
           'expanded source exceeds 128 KiB')

    # Existing ordinary-C lexer remains authoritative after expansion.
    func=b'long scalar(void){return '
    simple = {'unit.c':b'#define K 0x1l\n'+func+b'K;}\n'}
    w,row,_=check('old-width-compile',simple)
    same = files('direct-old-width',{'unit.c':b'              \n'+func+b'0x1l;}\n'})
    run([compiler,*includes,'-c','unit.c','-MMD'],w)
    run([previous,'-c','unit.c','-MMD'],same)
    assert all((w/f).read_bytes() == (same/f).read_bytes() for f in ('unit.o','unit.d'))
    row['object']='unit.o'
    wide=files('direct-wide-refused',{'unit.c':func+low+b';}\n'})
    err='integer literal outside 32-bit subset'
    diag=run([previous,'-c','unit.c'],wide,ok=False)
    assert diag.stderr == f'unit.c:1:{len(func)+1}: error: {err}\n'.encode()
    w,row,_=check('wide-codegen',{'unit.c':b'#define K '+low+b'\n'+func+b'K;}\n'})
    run([compiler,*includes,'-c','unit.c','-MMD'],w)
    run([compiler,'-c','unit.c','-MMD'],wide)
    assert (w/'unit.o').read_bytes()==(wide/'unit.o').read_bytes()
    row['object']='unit.o'

    root = b'''#define LIMIT __LONG_MAX
#include <bits/alltypes.h>
#if defined(__LONG_MAX)
#if ~LIMIT < 0
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
#else
int result(void){return 23;}
#endif
'''
    for label, data, value in [('initial',alltypes,11),('edited',edited,19),
                               ('removed',removed,23),('restored',alltypes,11)]:
        w,row,_=check('owned-'+label,{'unit.c':root,path:data})
        row['object']='unit.o'
        driver=f'int result(void);int main(void){{return result()!={value};}}\n'
        (w/'driver.c').write_text(driver)
        for cc,obj in (([compiler],'unit.o'),([*gcc,'-nostdinc'],'oracle.o')):
            run([*cc,*includes,'-c','unit.c','-MMD','-MF',obj+'.d','-MT','unit.o','-o',obj],w,tool_env=env)
            assert (w/(obj+'.d')).read_bytes()==f'unit.o: unit.c {path}\n'.encode()
            run(['cc','driver.c',obj,'-o','app'],w,tool_env=env);run(['./app'],w)

def bare_ll(previous):
    limit = (ref/'usr/include/limits.h').read_bytes()
    eth = (ref/'usr/include/linux/ethtool.h').read_bytes()
    assert hashlib.sha256(limit).hexdigest() == 'd6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12'
    exact = limit.splitlines(keepends=True)[31]
    assert exact == b'#define LLONG_MAX  0x7fffffffffffffffLL\n'
    pair = eth.splitlines(keepends=True)[1428:1430]
    assert pair == [b'#define ETHTOOL_RX_FLOW_SPEC_RING\t0x00000000FFFFFFFFLL\n',
                    b'#define ETHTOOL_RX_FLOW_SPEC_RING_VF\t0x000000FF00000000LL\n']
    quote=b'#define RAW(x) #x\n#define FWD(x) RAW(x)\n'
    paste=b'#define CAT(a,b) a ## b\n#define JOIN(a,b) CAT(a,b)\n'
    use=b'#include "only.h"\n'+quote+paste+b'''LLONG_MAX RAW(LLONG_MAX) FWD(LLONG_MAX)
CAT(pre_,LLONG_MAX) JOIN(pre_,LLONG_MAX)
#if ~LLONG_MAX<0
signed_limit
#endif
'''
    w,row,text=accepted('hex-ll-limits',{'unit.c':use,'only.h':b'\n'*31+exact})
    out=b'0x7fffffffffffffffLL'
    assert len(tokens(text,w))==6 and b'"LLONG_MAX" "'+out+b'"' in text
    assert b'pre_LLONG_MAX pre_'+out in text
    assert run([previous,*flags,'unit.c'],w,ok=False).stderr==f'only.h:32:20: error: {reason}\n'.encode()
    call=use.index(b'LLONG_MAX RAW')
    off=text.index(out)
    loc=dict(file='unit.c',line=use[:call].count(b'\n')+1,column=call-use.rfind(b'\n',0,call))
    row.update(locate=[off,off+len(out)-1],locations=[loc,loc])
    unit=b'#include "only.h"\nETHTOOL_RX_FLOW_SPEC_RING ETHTOOL_RX_FLOW_SPEC_RING_VF\n'
    w,_,text=accepted('hex-ll-ethtool-extract',{'unit.c':unit,'only.h':b'\n'*1428+b''.join(pair)})
    assert text.split()==[b'0x00000000FFFFFFFFLL',b'0x000000FF00000000LL']
    assert run([previous,*flags,'unit.c'],w,ok=False).stderr==f'only.h:1429:35: error: {reason}\n'.encode()
    typed=b'''#if (~LO<0) && (-1<LO) && !(~HI<0) && !(-1<HI)
matched
#endif
'''
    high=b'0x8000000000000000ll'
    _,_,text=accepted('hex-ll-use-type',{'unit.c':b'#define LO '+out+b'\n#define HI '+high+b'\n'+typed})
    direct=files('direct-bare-ll-type',{'unit.c':typed.replace(b'LO',out).replace(b'HI',high)})
    assert text.split()==run([previous,*flags,'unit.c'],direct).stdout.split()==[b'matched']
    for tag,spelling in [('short-lower',b'0x1ll'),('hex-cap',b'0XFFFFFFFFFFFFFFFFLL'),
                         ('width-16',b'0x0000000000000001ll')]:
        accepted('hex-ll-'+tag,{'unit.c':b'#define W '+spelling+b'\nW\n'})
    for tag,spelling in [('mixed',b'0x1lL'),('17-digits',b'0x00000000000000001LL'),
                         ('decimal',b'1LL'),('octal',b'012LL'),('dot',b'0x1LL.0'),
                         ('name',b'0x1LLnew'),('extra-token',b'0xELL+1'),('no-hex',b'0xLL')]:
        rejected('hex-ll-'+tag,{'unit.c':b'#define W '+spelling+b'\nW\n'},1,11,reason,
                 old=True,previous=previous)
    for exe in previous,compiler:
        r=run([exe,*flags,'-DW=0x1LL','-x','c','-'],data=b'W\n',ok=False)
        assert r.returncode==1 and r.stderr==b'-:1:1: error: macro value must be a single integer token or empty\n'
    unit=b'int value(void){return 0x1LL;}\n'
    w=files('direct-bare-ll-codegen',{'unit.c':unit})
    assert run([previous,'-c','unit.c'],w,ok=False).stderr==b'unit.c:1:24: error: integer literal outside 32-bit subset\n'
    run([compiler,'-c','unit.c'],w)
    expanded=b'#define W 0x1LL\n'+unit.replace(b'0x1LL',b'W')
    q,row,_=accepted('hex-ll-ordinary-codegen',{'unit.c':expanded})
    run([compiler,'-c','unit.c'],q)
    assert (q/'unit.o').read_bytes()==(w/'unit.o').read_bytes()
    row['object']='unit.o'

original = len(cases)
if a.long_baseline:
    single_long(a.long_baseline.resolve())
single_count = len(cases) - original
if a.ll_baseline:
    bare_ll(a.ll_baseline.resolve())
(results/'manifest.json').write_text(json.dumps(cases, indent=2)+'\n')
print(f'Pinned GCC {version}: unchanged word.h 874 tokens, 5 exact ONES uses, {original} native/Worker cases')
if a.long_baseline:
    print(f'Pinned GCC {version}: {single_count} borrowed hex L native/Worker cases')
if a.ll_baseline:
    print(f'Pinned GCC {version}: {len(cases)-original-single_count} borrowed hex LL native/Worker cases')
