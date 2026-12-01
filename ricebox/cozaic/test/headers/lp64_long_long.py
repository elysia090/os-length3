#!/usr/bin/env python3
"""Distinct LP64 signed/unsigned long long, through the real limits.h and ELF ABI."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'baseline', 'reference-root', 'tokenizer', 'results'):
    p.add_argument('--' + option, required=True, type=Path)
a = p.parse_args()
cozaic, old, root, tokenizer, out = (
    getattr(a, k).resolve() for k in ('compiler', 'baseline', 'reference_root', 'tokenizer', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS', 'MAKEFILES', 'MFLAGS',
          'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(k, None)
strict = {**env, 'PATH': ''}


def run(argv, cwd=out, *, status=0, settings=env, data=None):
    r = subprocess.run(list(map(str, argv)), cwd=cwd, env=settings, input=data,
                       timeout=30, capture_output=True)
    assert r.returncode == status, (argv, r.returncode, r.stdout, r.stderr)
    return r


gcc = root / 'usr/bin/gcc'
make = root / 'usr/bin/make'
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert (target, version) == ('x86_64-alpine-linux-musl', '16.2.0')
assert run([make, '--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors', '-O2']
system = [*ref, '-nostdinc', '-undef']
ld = env.get('CC_LINKER', 'cc')
rows = []


def sha(b):
    return hashlib.sha256(b).hexdigest()


def write(w, files):
    for k, data in files.items():
        q = w / k
        q.parent.mkdir(parents=True, exist_ok=True)
        q.write_bytes(data)


def tokens(pp, cwd):
    r = run([tokenizer, '-fsyntax-only', '-x', 'cpp-output', '-Xclang', '-dump-tokens', '-'],
            cwd, data=pp)
    lines = r.stderr.splitlines()
    assert lines and all(b'\tLoc=<' in line for line in lines), lines
    return [x.split(b'\t', 1)[0] for x in lines if not x.startswith(b'eof ')]


def accept(name, src, supplied=None, deps=None):
    w = out / name
    files = {'unit.c': src, **(supplied or {})}
    write(w, files)
    row = dict(name=name, inputs=list(files), pp='unit.i', object='unit.o')
    opt = []
    if deps is not None:
        opt = ['-Iinc']
        row.update(includeRoot='inc', deps=['unit.c', *deps])
    args = [*opt, '-E', '-P', 'unit.c']
    pp = run([cozaic, *args], w, settings=strict).stdout
    reference = run([*system, *args], w).stdout
    observed = tokens(pp, w)
    assert observed == tokens(reference, w), name
    (w / 'unit.i').write_bytes(pp)
    run([cozaic, *opt, '-MMD', '-c', 'unit.c'], w, settings=strict)
    run([*system, *opt, '-MMD', '-MT', 'unit.o', '-c', 'unit.c', '-o', 'gcc.o'], w)
    exact = ('unit.o: ' + ' '.join(row.get('deps', row['inputs'])) + '\n').encode()
    assert (w / 'unit.d').read_bytes() == exact
    assert (w / 'gcc.d').read_bytes().replace(b'\\\n', b' ').split() == exact.split()
    rows.append(row)
    return w, row, len(observed)


def link(w, driver, args=()):
    for object_ in ('unit.o', 'gcc.o'):
        run([ld, out / (driver + '.o'), object_, '-o', 'app-' + object_], w)
        run(['./app-' + object_, *args], w)


paths = ['inc/limits.h', 'inc/features.h', 'inc/bits/alltypes.h', 'inc/bits/limits.h']
headers = {k: (root / 'usr/include' / k[4:]).read_bytes() for k in paths}
assert sha(headers[paths[0]]) == 'd6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12'
seeds = b'''#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
'''
use = b'''#include <limits.h>
long long upper(void){return LLONG_MAX;}
long long lower(void){return LLONG_MIN;}
unsigned long long all(unsigned long long x){return x^ULLONG_MAX;}
'''
base = seeds + use
posix = seeds + b'#define _POSIX_C_SOURCE 200809\n' + use
limits_driver = b'''long long upper(void),lower(void);
unsigned long long all(unsigned long long);
int main(int argc,char **argv){(void)argv;
    long long max=0x7fffffffffffffffLL-(argc>1);
    unsigned long long x=0x812345679abcdef0ULL;
    return upper()!=max || lower()!=(-max-1) || all(x)!=(x^(2ULL*max+1));
}
'''
write(out, {'limits-driver.c': limits_driver})
run([*ref, '-c', 'limits-driver.c'])
for name, source, deps in [('base', base, paths[:-1]), ('posix', posix, paths)]:
    w, row, count = accept(name, source, headers, deps)
    assert count == 50
    before = run([old, '-Iinc', '-c', 'unit.c'], w, status=1, settings=strict)
    line = 8 + (name == 'posix')
    assert before.stderr == f'unit.c:{line}:30: error: integer literal outside 32-bit subset\n'.encode()
    pp = (w / 'unit.i').read_bytes()
    spelling = b'0x7fffffffffffffffLL'
    offset = pp.index(spelling)
    row.update(locate=[offset, offset + len(spelling) - 1],
               locations=[dict(file='unit.c', line=line, column=30)] * 2)
    link(w, 'limits-driver')
stock = out / 'posix'
stock_object = (stock / 'unit.o').read_bytes()
depfile = (stock / 'unit.d').read_bytes()
assert stock_object == (out / 'base/unit.o').read_bytes()
spelling = b'#define LLONG_MAX  0x7fffffffffffffffLL'
mutated = spelling.replace(b'ffLL', b'feLL')
assert headers[paths[0]].count(spelling) == 1 and len(spelling) == len(mutated)
edit = {**headers, paths[0]: headers[paths[0]].replace(spelling, mutated)}
edited, _, _ = accept('edited', posix, edit, paths)
assert (edited / 'unit.o').read_bytes() != stock_object
link(edited, 'limits-driver', ['edited'])

with tempfile.TemporaryDirectory(prefix='cozaic-lp64-ll-make-') as tmp:
    w = Path(tmp)
    write(w, {'unit.c': posix, 'driver.c': limits_driver, **headers})
    (w / 'Makefile').write_text('''app: unit.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -Iinc -MMD -c $<
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d
''')
    for f in w.rglob('*'):
        if f.is_file():
            os.utime(f, (1700000000, 1700000000))
    cmd = [make, '-rR', '--no-print-directory', 'app', 'COZAIC=' + str(cozaic),
           'LINKER=' + ld, 'REFERENCE=' + ' '.join(map(str, ref))]
    run(cmd, w)
    run(['./app'], w)
    run([*cmd, '-q'], w)
    assert (w / 'unit.o').read_bytes() == stock_object and (w / 'unit.d').read_bytes() == depfile
    outputs = ('app', 'unit.o', 'driver.o')
    for f in outputs:
        os.utime(w / f, (1700000001, 1700000001))
    (w / paths[0]).write_bytes(edit[paths[0]])
    os.utime(w / paths[0], (1700000002, 1700000002))
    run([*cmd, '-q'], w, status=1)
    run(cmd, w)
    run(['./app', 'edited'], w)
    run([*cmd, '-q'], w)
    assert {f for f in outputs if (w / f).stat().st_mtime_ns != 1700000001 * 10**9} == {'app', 'unit.o'}
    assert (w / 'unit.o').read_bytes() == (edited / 'unit.o').read_bytes()
    assert (w / 'unit.d').read_bytes() == depfile

# Independent table: choose by ISO integer conversion rank/representability,
# then use the corresponding named type in the pinned GCC-only _Generic.
types = ('int', 'unsigned int', 'long', 'unsigned long', 'long long', 'unsigned long long')
suffix = ('', 'U', 'L', 'UL', 'LL', 'ULL')
limits = (
    (-2**31, -1, 0, 1, 2**31 - 1), (0, 1, 2**31, 2**32 - 1),
    (-2**63, -1, 0, 1, 2**63 - 1), (0, 1, 2**32, 2**63, 2**64 - 1),
    (-2**63, -1, 0, 1, 2**63 - 1), (0, 1, 2**32, 2**63, 2**64 - 1))
uac = (
    (0, 1, 2, 3, 4, 5), (1, 1, 2, 3, 4, 5), (2, 2, 2, 3, 4, 5),
    (3, 3, 3, 3, 5, 5), (4, 4, 4, 5, 4, 5), (5, 5, 5, 5, 5, 5))


def constant(n, t):
    if n == -(2**31) or n == -(2**63):
        return f'(-{(-n - 1)}{suffix[t]}-1)'
    return f'{n}{suffix[t]}'


def compare_value(n, m, t):
    if t & 1:
        bits = 64 if t > 1 else 32
        return int(n % (1 << bits) < m % (1 << bits))
    return int(n < m)


matrix = []
projection = []
driver = ['_Static_assert(sizeof(int)==4&&sizeof(long)==8&&sizeof(long long)==8,"LP64");']
body = []
for i, j in itertools.product(range(6), repeat=2):
    name = f'cmp_{i}{j}'
    signature = f'int {name}({types[i]} a,{types[j]} b)'
    source = signature + '{return a<b;}'
    matrix.append(source)
    projection.append(source.replace('long long', 'long'))
    driver.append(signature + ';')
    t = uac[i][j]
    driver.append(f'_Static_assert(_Generic(({types[i]})0+({types[j]})0,'
                  f'{types[t]}:1,default:0),"UAC {i} {j}");')
    for n, m in itertools.product(limits[i], limits[j]):
        body.append(f'if({name}({constant(n, i)},{constant(m, j)})!={compare_value(n,m,t)})return 1;')
rank_checks = len(body)

# All ten exact long-long suffix spellings, each of the compact tail
# counts, old long physical leading zeros before the u32 payload bound,
# and the signed/unsigned boundary distinct from the low half.
forms = ['ll', 'LL'] + [l + u if order else u + l
                       for l, u, order in itertools.product(('ll', 'LL'), 'uU', range(2))]
samples = [(d, s, int(d, base_)) for d, base_ in
           [('4294967295', 10), ('037777777777', 8), ('0xffffffff', 16)] for s in forms]
samples += [(d, forms[i % len(forms)], int(d, 16)) for i, d in enumerate(
    ('0x100000000', '0x1abcdefabcdef', '0x12aaa88d00fefe', '0x12345abcdef6789', '0x7123456789abcdef',
     '0X8123456789abcdef', '0x0000000100000000', '0xffffffffffffffff'))]
samples += [('0x7fffffffffffffff', 'LL', 2**63 - 1), ('0x8000000000000000', 'LL', 2**63),
            ('0x' + '0' * 32 + '7', 'llu', 7), ('0777', 'ULL', 511)]
assert {max(0, len(format(value, 'x')) - 12) for _, _, value in samples} == set(range(5))
for i, (digits, suff, value) in enumerate(samples):
    spelling = digits + suff
    uns = 'u' in suff.lower() or value >= 2**63
    t = 4 + uns
    # Equal value test, and an actual sign-sensitive consuming expression.
    # ~x never overflows and chooses either the signed or unsigned comparison.
    defs = (f'unsigned long long literal_{i}(void){{return {spelling};}}',
            f'int literal_sign_{i}(void){{return ~{spelling}<0;}}')
    matrix.extend(defs)
    l = suff.replace('ll', 'l').replace('LL', 'L')
    projection.extend(s.replace('long long', 'long').replace(spelling, digits + l) for s in defs)
    driver += [f'unsigned long long literal_{i}(void);int literal_sign_{i}(void);',
               f'_Static_assert(_Generic({spelling},{types[t]}:1,default:0),"literal {i}");']
    body.append(f'if(literal_{i}()!=0x{value:x}ULL||literal_sign_{i}()!='
                f'{int(not uns and value < 2**63)})return 2;')

abi = '''typedef signed long long int LL; typedef unsigned long long int ULL;
typedef long long LL; typedef unsigned long long ULL;
ULL gcc_peer(int, unsigned int, long, unsigned long, LL, ULL, ULL);
ULL seventh(int, unsigned int, long, unsigned long, LL, ULL, ULL);
ULL seventh(int a,unsigned int b,long c,unsigned long d, LL e, ULL f, ULL last){
    ULL x=last;
    LL y=e;
    x=x^y;
    return x^f^d^c^b^a;
}
ULL round_trip(ULL high){return gcc_peer(-2,3U,-4L,5UL,-6LL,7ULL,high);}
LL shift_s(LL x){return x>>1LL;}
ULL shift_u(ULL x){return x>>1ULL;}
LL div_s(LL a,LL b){return a/b;}
ULL rem_u(ULL a,ULL b){return a%b;}
'''
matrix.append(abi)
projection.append(abi.replace('long long','long').replace('-6LL','-6L')
                  .replace('7ULL','7UL').replace('1LL','1L').replace('1ULL','1UL'))
driver.append('''typedef long long LL; typedef unsigned long long ULL;
ULL seventh(int, unsigned int, long, unsigned long, LL, ULL, ULL);
ULL round_trip(ULL);
LL shift_s(LL); ULL shift_u(ULL);
LL div_s(LL,LL); ULL rem_u(ULL,ULL);
ULL gcc_peer(int a,unsigned int b,long c,unsigned long d, LL e, ULL f, ULL last){
    return seventh(a,b,c,d,e,f,last);
}
''')
body += [
    'if(round_trip(0xa000000000000001ULL)!=(0xa000000000000001ULL^'
    '7ULL^5UL^(ULL)-4L^3U^(ULL)-2^(ULL)-6LL))return 3;',
    'if(shift_s(-4503599627370496LL)!=-2251799813685248LL||'
    'shift_u(0xff00000000000001ULL)!=0x7f80000000000000ULL)return 4;',
    'if(div_s(-4294967299LL,2LL)!=-2147483649LL||'
    'rem_u(0x8000000000000001ULL,7ULL)!=2ULL)return 5;']
driver += ['int main(void){', *body, 'return 0;}']
actual = ('\n'.join(matrix) + '\n').encode()
carrier = ('\n'.join(projection) + '\n').encode()
w, _, _ = accept('matrix', actual)
write(out, {'matrix-driver.c': ('\n'.join(driver) + '\n').encode()})
run([*ref, '-c', 'matrix-driver.c'])
link(w, 'matrix-driver')
write(w, {'carrier.c': carrier})
run([old, '-c', 'carrier.c'], w, settings=strict)
assert (w / 'unit.o').read_bytes() == (w / 'carrier.o').read_bytes()

# Independent relocation and typed instruction shapes, not GCC text equality.
raw, sections, symbols, relocs = read_et_rel(w / 'unit.o')
text = next(x for x in sections if x['name'] == '.text')
decoded = decode_text(w / 'unit.o', section_bytes(raw, text))
by_name = {f['name']: f for f in symbols if f['type'] == 2 and f['section'] == text['index']}
def words(name):
    return [word for at, (size, word) in decoded.items() if includes(by_name[name], at, size)]
for name, op in [('cmp_41', 'setl al'), ('cmp_43', 'setb al'),
                 ('shift_s', 'sar rax,1'), ('shift_u', 'shr rax,1'),
                 ('div_s', 'cqo'), ('div_s', 'idiv rcx'), ('rem_u', 'div rcx')]:
    assert op in words(name), (name, words(name))
assert len(relocs) == 1, relocs
_, info, addend = relocs[0]
assert info & 0xffffffff == 4 and symbols[info >> 32]['name'] == 'gcc_peer' and addend == -4

assert 'mov rax,QWORD PTR [rbp+0x10]' in words('seventh'), words('seventh')

# The largest live token table still has a slot for exactly one wide
# literal; the next case below differs by one empty statement.
cap = 'unsigned long long cap(void){\n' + ';' * (47999-12) + '\nreturn 0x8000000000000000LL;'
accept('token-last-slot', (cap + '}\n').encode())

# The newly admitted LL kinds must not reach dword/aggregate payloads
# or name-spelling readers, or accidentally broaden PP/-D.
refuse = 'integer literal outside 32-bit subset'
checks = [
    ('token-past-last-slot', cap + ';@}', 'token capacity exceeded', 0),
    ('typedef-conflict', 'typedef long T; typedef long long @T;', 'conflicting typedef types', 1),
    ('param-conflict', 'long long f(long); long long @f(long long);', 'conflicting parameter type', 1),
    ('return-conflict', 'long f(void); long long @f(void);', 'conflicting function declaration', 1),
    ('reordered-specifier', 'long long @unsigned f(void){return 1;}', 'expected declaration name', 0),
    ('global', 'long long @v=1;', 'only int/unsigned scalar global data is supported', 0),
    ('int-data', 'int v=@1LL;', 'expected scalar integer initializer', 0),
    ('enum', 'enum E {Name=@1LL}; int f(void){return Name;}', 'expected one integer or earlier enumerator', 0),
    ('array', 'long long f(void){long long @a[2];return 0;}', 'arrays of 64-bit integers are outside scalar transport', 0),
    ('array-size', 'int f(void){int a[@2LL];return 0;}', 'expected constant array length', 0),
    ('cast', 'long long f(int x){return @(long long)x;}', '64-bit integer casts are outside scalar transport', 0),
    ('compound', 'void f(long long x){x+=1@;}', '64-bit integer operation outside scalar transport', 0),
    ('pair', 'struct P {long long @a;int b;}; int f(void){return 0;}', 'pair members must be two differently named int/unsigned fields', 0),
    ('tag-take', 'struct Good { int a,b; }; struct @0xa00000000ULL x;', 'expected pair struct tag', 1),
    ('member-take', 'struct Good { int a,b; }; int f(void){struct Good b={1,2};return b. @0xa00000000LL;}', 'expected pair member name', 1),
    ('decimal-wide', 'long long f(void){return @4294967296LL;}', refuse, 0),
    ('octal-wide', 'long long f(void){return @040000000000uLL;}', refuse, 0),
    ('extra-digit-zero', 'long long f(void){return @0x00000000100000000LL;}', refuse, 0),
    ('top-overflow', 'long long f(void){return @0x10000000000000000ULL;}', refuse, 1),
    ('bad-suffix', 'long long f(void){return @1Ll;}', refuse, 1),
    ('bad-duplicate-u', 'long long f(void){return @1ULLu;}', refuse, 1),
    ('bad-adjacent-name', 'long long f(void){return @1LLx;}', refuse, 1),
    ('bad-adjacent-digit', 'long long f(void){return @1ULL2;}', refuse, 1),
    ('bad-adjacent-dot', 'long long f(void){return @1ll.0;}', refuse, 1),
    ('pp-decimal', '#define N @2ULL\nlong long f(void){return N;}', 'macro value must be a single integer or identifier token, or empty', 0),
    ('pp-expanded-diagnostic', '#define N 0x8000000000000000LL\nint f(void){int a[@N >> 63];return 0;}', 'expected constant array length', 0),
]
for name, marked, reason, expected in checks:
    t = marked.index('@')
    column = t - marked.rfind('\n', 0, t)
    line = 2 + marked[:t].count('\n')
    data = ('// preceding physical line\r\n' + marked.replace('@', '').replace('\n', '\r\n') + '\r\n').encode()
    w = out / name
    write(w, {'unit.c': data, 'unit.o': stock_object, 'unit.d': depfile})
    bad = run([cozaic, '-c', 'unit.c', '-MMD'], w, settings=strict, status=1)
    diag = f'unit.c:{line}:{column}: error: {reason}\n'.encode()
    assert not bad.stdout and bad.stderr == diag, (name, bad.stderr, diag)
    assert (w / 'unit.o').read_bytes() == stock_object and (w / 'unit.d').read_bytes() == depfile
    assert not list(w.glob('.cozaic-*.tmp'))
    run([*system, '-fsyntax-only', 'unit.c'], w, status=expected)
    rows.append(dict(name=name, inputs=['unit.c'], phase='object',
                     error=dict(file='unit.c', line=line, column=column, reason=reason)))
typed, _, _ = accept('type-only', b'long long keep(long long a){return a;}\n')
former = run([old, '-c', 'unit.c'], typed, status=1, settings=strict)
assert former.stderr == b'unit.c:1:6: error: expected declaration name\n'
for exe in (old, cozaic):
    bad = run([exe, '-DW=0x1LL', '-E', '-P', '-x', 'c', '-'], status=1,
              settings=strict, data=b'W\n')
    assert bad.stderr == b'-:1:1: error: macro value must be a single integer token or empty\n'

(out / 'manifest.json').write_text(json.dumps(rows, indent=2) + '\n')
result = dict(fixtures=len(rows), literalForms=len(samples), typePairs=36, rankedValues=rank_checks,
              limitsTokens=50, sameCarrierELF=True, trueNominalConflicts=True, stackArg=7,
              limits=sha(stock_object), matrix=sha((out / 'matrix/unit.o').read_bytes()))
(out / 'native.json').write_text(json.dumps(result, indent=2) + '\n')
print(json.dumps(result))
