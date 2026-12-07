#!/usr/bin/env python3
"""Replay bounded qword compound assignment on actual mix and line routines."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p = argparse.ArgumentParser(description=__doc__)
for opt in ('compiler', 'baseline', 'reference-root', 'results'):
    p.add_argument('--' + opt, required=True, type=Path)
p.add_argument('--and-baseline', type=Path)
p.add_argument('--tokenizer', type=Path)
a = p.parse_args()
if a.and_baseline and not a.tokenizer:
    p.error('--and-baseline requires --tokenizer for pinned CPP token parity')
cli, old, root, out = (getattr(a, k).resolve() for k in
                       ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS',
          'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(k, None)
strict = {**env, 'PATH': ''}


def run(args, cwd=out, *, status=0, settings=env):
    r = subprocess.run(list(map(str, args)), cwd=cwd, env=settings,
                       capture_output=True, timeout=30)
    assert r.returncode == status, (args, r.returncode, r.stdout, r.stderr)
    return r


def digest(blob):
    return hashlib.sha256(blob).hexdigest()


def write(d, files):
    d.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        (d / name).write_bytes(data)


gcc, make = (root / 'usr/bin' / name for name in ('gcc', 'make'))
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
assert (version, target) == ('16.2.0', 'x86_64-alpine-linux-musl')
assert run([make, '--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors']
ld = env.get('CC_LINKER', 'cc')
rows = []


def admit(name, source, files=None, *, legacy=False, locate=None):
    d = out / name
    files = {'unit.c': source, **(files or {})}
    write(d, files)
    opts = ['-E', '-P', 'unit.c']
    pp = run([cli, *opts], d, settings=strict).stdout
    assert pp == run([old, *opts], d, settings=strict).stdout
    (d / 'unit.i').write_bytes(pp)
    args = ['-c', '-MMD', 'unit.c']
    run([cli, *args], d, settings=strict)
    run([*ref, '-O0', '-fno-inline', *args, '-MT', 'unit.o', '-MF', 'gcc.d', '-o', 'gcc.o'], d)
    dep = ('unit.o: ' + ' '.join(files) + '\n').encode()
    assert (d / 'unit.d').read_bytes() == (d / 'gcc.d').read_bytes() == dep
    if legacy:
        run([old, *args, '-o', 'previous.o'], d, settings=strict)
        assert (d / 'unit.o').read_bytes() == (d / 'previous.o').read_bytes()
        assert (d / 'previous.d').read_bytes() == dep.replace(b'unit.o:', b'previous.o:', 1)
    row = dict(name=name, inputs=list(files), pp='unit.i', object='unit.o')
    if locate:
        spelling, file, line, column = locate
        offset = pp.index(spelling)
        row.update(locate=[offset], locations=[dict(file=file, line=line, column=column)])
    rows.append(row)
    return d


def link(d, driver, *args):
    for name in ('unit.o', 'gcc.o'):
        run([ld, out / (driver + '.o'), name, '-o', 'app-' + name], d)
        run(['./app-' + name, *args], d)


def text(path):
    raw, sections, symbols, relocations = read_et_rel(path)
    sec = next(x for x in sections if x['name'] == '.text')
    code = section_bytes(raw, sec)
    decoded = decode_text(path, code)
    funcs = {s['name']: s for s in symbols if s['type'] == 2 and s['section'] == sec['index']}
    return code, decoded, funcs, sections, symbols, relocations


def audit_updates(path, by_function):
    code, decoded, funcs, _, _, _ = text(path)
    updates = {'^': ('xor rax,rcx', b'\x48\x31\xc8'),
               '*': ('imul rax,rcx', b'\x48\x0f\xaf\xc1'),
               '&': ('and rax,rcx', b'\x48\x21\xc8')}
    counts = {'^': 0, '*': 0}
    for name, expected in by_function.items():
        ops = [(at, n, op) for at, (n, op) in decoded.items() if includes(funcs[name], at, n)]
        load = [i for i, (_, _, op) in enumerate(ops) if op == 'mov rax,QWORD PTR [rdx]']
        store = [i for i, (_, _, op) in enumerate(ops) if op == 'mov QWORD PTR [rdx],rax']
        observed = []
        assert len(load) == len(store) == len(expected), (name, load, store)
        # Consumers are decoded, not matched as arbitrary byte substrings.
        for i in load:
            at, n, _ = ops[i]
            assert code[at:at+n] == b'\x48\x8b\x02'
            assert ops[i-2][2].startswith('lea rdx,[rbp') and ops[i-1][2] == 'push rdx'
            assert ops[i+1][2] == 'push rax'
        for i in store:
            at, n, _ = ops[i]
            assert code[at:at+n] == b'\x48\x89\x02'
            assert ops[i-3][2] == 'pop rcx' and ops[i-1][2] == 'pop rdx'
            at, n, op = ops[i-2]
            k, = [k for k, (instruction, encoding) in updates.items()
                  if op == instruction and code[at:at+n] == encoding]
            observed.append(k)
            counts[k] = counts.get(k, 0) + 1
        assert ''.join(observed) == expected, (name, observed, expected)
    return counts


sources = here.parents[2]
zoxide = (sources / 'you/zoxide/zoxide.c').read_bytes()
word = (sources / 'toolchain/word.h').read_bytes()
assert digest(zoxide) == '759240cb78f6886557e1fcb3716fbc1f1061512fdb5fc7f40c07b9b20e97801a'
assert digest(word) == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
mix, u64 = zoxide[8153:8260], word[431:458]
assert digest(mix) == 'b5cdcb6938d20526d0611df9bc4642e54ba018da63713ffc49ce8d5ac2a8167c'
assert digest(u64) == '2cc8054d3c3ec954b2aaca0bd69ee75a394a153f623e33ec83b08ef1e4b57976'
entry = b'u64 entry(u64 x){return mix(x);}\n'
authentic = u64 + mix + entry
assert len(authentic) == 167
assert digest(authentic) == 'af039b1dfd7e3f31f14cec092ab4fad1ace0caa372bd0d8b077cedac3dfb065d'
historical = out / 'historical'
write(historical, {'unit.c': authentic})
err = run([old, '-c', '-MMD', 'unit.c'], historical, status=1, settings=strict)
assert not err.stdout and err.stderr == b'unit.c:3:15: error: 64-bit integer operation outside scalar transport\n'
assert not list(historical.glob('unit.[od]'))

stock = admit('mix', authentic)
code, decoded, funcs, sect, syms, rels = text(stock / 'unit.o')
assert next(s for s in sect if s['name'] == '.symtab')['info'] == 3
assert [(s['name'], s['bind']) for s in syms[2:]] == [('mix', 0), ('entry', 1)]
assert list(funcs) == ['mix', 'entry'] and not rels
direct, = [at for at, (n, _) in decoded.items()
           if includes(funcs['entry'], at, n) and n == 5 and code[at] == 0xe8]
disp, = struct.unpack_from('<i', code, direct + 1)
local_target = funcs['mix']['value']
assert direct + 5 + disp == local_target
mix_counts = audit_updates(stock / 'unit.o', {'mix': '^*^'})
constants = (0xd6e8feb86659fd93, 0xd6e8feb86659fd95)
assert mix.count(b'0xd6e8feb86659fd93') == 1
header = u64 + mix
edit = header.replace(b'0xd6e8feb86659fd93', b'0xd6e8feb86659fd95')
assert len(header) == len(edit) and header != edit
src = b'#include "mix.h"\n' + entry
inc = admit('header', src, {'mix.h': header}, locate=(b'0xd6e8feb86659fd93ull', 'mix.h', 4, 8))
changed = admit('edited', src, {'mix.h': edit}, locate=(b'0xd6e8feb86659fd95ull', 'mix.h', 4, 8))
stock_bits, change_bits = [(d / 'unit.o').read_bytes() for d in (inc, changed)]
assert stock_bits == (stock / 'unit.o').read_bytes() != change_bits
relay = admit('relay', u64 + b'u64 entry(u64); u64 relay(u64 x){return entry(x);}\n', legacy=True)
modulus = 2**64


def mix_model(x, constant):
    a = x ^ (x // 2**32)
    b = a * constant % modulus
    return b ^ (b // 2**32)


def ull(x):
    return hex(x % modulus) + 'ULL'


words = [0, *[1 << bit for bit in range(64)], modulus-1, 0xaaaaaaaa55555555, 0x0123456789abcdef]
seed = 0xe8fc0b9132a5746d
for _ in range(513):
    seed = (1664525 * seed + 1013904223) % modulus
    words.append(seed)
assert len(set(words)) == len(words) == 581
mix_driver = (u64.decode() + '''
_Static_assert(sizeof(int)==4 && sizeof(long)==8 && sizeof(long long)==8,"LP64");
u64 entry(u64),relay(u64);
static const struct Row { u64 in,stock,changed; } rows[]={
''' + ''.join('{' + ','.join(map(ull, (x, *(mix_model(x, c) for c in constants)))) + '},\n'
              for x in words) + '''};
int main(int argc,char **argv){(void)argv;
    for(unsigned i=0;i<sizeof(rows)/sizeof(rows[0]);++i){
        u64 x=rows[i].in,w=argc>1?rows[i].changed:rows[i].stock;
#ifdef REVERSE
        if(relay(x)!=w)return 1;
#else
        if(entry(x)!=w)return 1;
#endif
    }
    return 0;
}
''').encode()
write(out, {'mix-driver.c': mix_driver})
run([*ref, '-O2', '-c', 'mix-driver.c'])
run([*ref, '-O2', '-DREVERSE', '-c', 'mix-driver.c', '-o', 'reverse-driver.o'])
link(stock, 'mix-driver')
link(changed, 'mix-driver', 'edited')
run([changed / 'app-unit.o'], changed, status=1)
run([changed / 'app-gcc.o'], changed, status=1)
for d, args in ((inc, []), (changed, ['edited'])):
    run([ld, out / 'reverse-driver.o', relay / 'unit.o', d / 'gcc.o', '-o', 'reverse'])
    run(['./reverse', *args])

# Make observes an actual quoted dependency on the extracted header.
with tempfile.TemporaryDirectory(prefix='cozaic-qword-update-make-') as tmp:
    d = Path(tmp)
    write(d, {'unit.c': src, 'mix.h': header, 'driver.c': mix_driver,
              'independent.c': b'int independent(void){return 29;}\n'})
    (d / 'Makefile').write_text('''app: unit.o independent.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -c -MMD $<
independent.o: independent.c
	$(COZAIC) -c -MMD $<
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d independent.d
''')
    for f in d.iterdir():
        os.utime(f, (1700000000, 1700000000))
    cmd = [make, '-rR', '--no-print-directory', 'app', 'COZAIC=' + str(cli),
           'LINKER=' + ld, 'REFERENCE=' + ' '.join(map(str, [*ref, '-O2']))]
    run(cmd, d); run(['./app'], d); run([*cmd, '-q'], d)
    outputs = ('app', 'unit.o', 'independent.o', 'driver.o')
    assert (d / 'unit.o').read_bytes() == stock_bits
    for i, value, expected, args in ((1, edit, change_bits, ['edited']), (3, header, stock_bits, [])):
        epoch = 1700000000 + i
        for f in outputs:
            os.utime(d / f, (epoch, epoch))
        dependency = d / 'mix.h'
        dependency.write_bytes(value)
        os.utime(dependency, (epoch + 1, epoch + 1))
        run([*cmd, '-q'], d, status=1); run(cmd, d); run(['./app', *args], d); run([*cmd, '-q'], d)
        assert {f for f in outputs if (d / f).stat().st_mtime_ns != epoch * 10**9} == {'unit.o', 'app'}
        assert (d / 'unit.o').read_bytes() == expected
        assert (d / 'unit.d').read_bytes() == b'unit.o: unit.c mix.h\n'

# Build a typed matrix with an independent explicit rank/range model.
# Omit undefined common signed overflow and out-of-range assignments to
# signed targets rather than turning a compiler-specific cast into C11.
types = ['int', 'unsigned int', 'long', 'unsigned long', 'long long', 'unsigned long long']
width = [32, 32, 64, 64, 64, 64]
values = [
    (0, 1, -1, -2**31, 2**31-1),
    (0, 1, 3, 2**31, 2**32-1),
    (0, 3, -1, -2**32, -2**63, 2**63-1),
    (0, 3, 2**32, 2**63, 2**64-1),
    (0, 5, -1, -2**33, -2**63, 2**63-1),
    (0, 5, 2**33, 2**63, 2**64-1),
]


def usual(l, r):
    sl, sr = l // 2, r // 2
    if l % 2 == r % 2:
        return l if sl >= sr else r
    si, ui = (r, l) if l % 2 else (l, r)
    if ui // 2 >= si // 2:
        return ui
    return si if width[si] > width[ui] else si + 1


def decode(x, ty):
    n = width[ty]
    v = x % 2**n
    return v if ty % 2 or v < 2**(n-1) else v - 2**n


def fits(x, ty):
    return decode(x, ty) == x


def oracle(op, x, y, lhs, rhs):
    common = usual(lhs, rhs)
    x, y = decode(x, common), decode(y, common)
    if op == '^':
        value = decode(x ^ y, common)
    else:
        value = x*y
        if not common % 2 and not fits(value, common):
            return None, 'overflow'
        value = decode(value, common)
    if not lhs % 2 and not fits(value, lhs):
        return None, 'implementation-defined'
    return decode(value, lhs) % modulus, None


matrix, prototypes, tables, cases = [], [], [], []
function_updates = {}
defined = 0
omitted = {'overflow': 0, 'implementation-defined': 0}
for op, lhs, rhs in itertools.product('^*', range(2, 6), range(6)):
    f = ('xor_' if op == '^' else 'mul_') + str(lhs) + str(rhs)
    proto = f'unsigned long long {f}({types[lhs]} x,{types[rhs]} y)'
    matrix.append(proto + '{' + types[lhs] + f' z=(x{op}=y); if(z!=x)return 1ULL;return z;}}')
    prototypes.append(proto + ';')
    function_updates[f] = op
    checks = []
    for (i, x), (j, y) in itertools.product(enumerate(values[lhs]), enumerate(values[rhs])):
        expected, error = oracle(op, x, y, lhs, rhs)
        if error:
            omitted[error] += 1
        else:
            checks.append(f'{{{i},{j},{ull(expected)}}}')
    defined += len(checks)
    tables.append(f'static const struct Row rows_{f}[]={{' + ','.join(checks) + '};')
    cases.append(f'''    for(unsigned i=0;i<sizeof(rows_{f})/sizeof(rows_{f}[0]);++i){{
        const struct Row p=rows_{f}[i];
        if({f}(v{lhs}[p.i],v{rhs}[p.j])!=p.want)return 2;
    }}''')

translated_matrix = admit('matrix', ('\n'.join(matrix) + '\n').encode())
matrix_counts = audit_updates(translated_matrix / 'unit.o', function_updates)
driver = ['_Static_assert(sizeof(long)==8 && sizeof(long long)==8, "LP64");', *prototypes]
for i, ty in enumerate(types):
    # Constants here are in the oracle TU, not a new Cozaic literal gate.
    def cval(x):
        return ull(x) if i % 2 else ('(-9223372036854775807LL-1)' if x == -2**63 else str(x) + 'LL')
    driver.append(f'static const {ty} v{i}[]={{' + ','.join(map(cval, values[i])) + '};')
driver += ['struct Row { unsigned i,j; unsigned long long want; };', *tables,
           'int main(void){', *cases, 'return 0;\n}']
write(out, {'matrix-driver.c': ('\n'.join(driver) + '\n').encode()})
run([*ref, '-O2', '-c', 'matrix-driver.c'])
link(translated_matrix, 'matrix-driver')

# Observe result type, captured old value/store, and calls to an
# independently compiled peer. Different nested slots avoid unsequenced UB.
effect_source = b'''
int signed_rhs(int);
unsigned int unsigned_rhs(unsigned int);
unsigned long long wide_rhs(unsigned long long);
unsigned long signed_source(unsigned long x,int b){return (x ^= signed_rhs(b));}
unsigned long unsigned_source(unsigned long x,unsigned int b){return (x *= unsigned_rhs(b));}
long nested(long x,unsigned long long y,unsigned int b){
    long r=(x ^= (y *= unsigned_rhs(b)));
    if(x!=r || y!=6ULL)return 101;
    return r;
}
int signed_result_x(long x,unsigned long long y){return (x ^= y) < -1L;}
int signed_result_m(long x,unsigned long long y){return (x *= y) < -1L;}
unsigned long long values_once(unsigned long long x){
    unsigned long long a=(x ^= wide_rhs(0x100000000ULL));
    unsigned long long b=(x *= wide_rhs(3ULL));
    return a ^ b ^ x;
}
'''
effects = admit('effects', effect_source)
effect_counts = audit_updates(effects / 'unit.o', {
    'signed_source': '^', 'unsigned_source': '*', 'nested': '*^',
    'signed_result_x': '^', 'signed_result_m': '*', 'values_once': '^*',
})
code, decoded, funcs, _, syms, rels = text(effects / 'unit.o')
seen = {}
for at, info, addend in rels:
    caller, = [name for name, f in funcs.items() if includes(f, at, 4)]
    assert info & 0xffffffff == 4 and addend == -4 and code[at-1] == 0xe8
    seen.setdefault(caller, []).append(syms[info >> 32]['name'])
assert seen == {'signed_source': ['signed_rhs'], 'unsigned_source': ['unsigned_rhs'],
                'nested': ['unsigned_rhs'], 'values_once': ['wide_rhs', 'wide_rhs']}
for name, command in (('signed_source', 'movsxd rax,eax'), ('unsigned_source', 'mov eax,eax'),
                      ('signed_result_x', 'setl al'), ('signed_result_m', 'setl al')):
    assert any(word == command and includes(funcs[name], at, n)
               for at, (n, word) in decoded.items()), (name, command)
# Verify one migrated historical negative is now in the actual object
# replay, while the old lp64_multiply gate retains the archived refusal.
tiny = admit('double', b'unsigned long f(unsigned long x){x*=2;return x;}\n')
assert audit_updates(tiny / 'unit.o', {'f': '*'}) == {'^': 0, '*': 1}
before = run([old, '-MMD', '-c', 'unit.c', '-o', 'historical.o'], tiny, status=1, settings=strict)
assert before.stderr == b'unit.c:1:38: error: 64-bit integer operation outside scalar transport\n', before.stderr
assert not list(tiny.glob('historical.[od]'))
effect_driver = b'''
unsigned long signed_source(unsigned long,int),unsigned_source(unsigned long,unsigned int);
long nested(long,unsigned long long,unsigned int);
int signed_result_x(long,unsigned long long),signed_result_m(long,unsigned long long);
unsigned long long values_once(unsigned long long);
static int sn,un,wn;
static unsigned long long log[2];
int signed_rhs(int x){++sn;return x;}
unsigned int unsigned_rhs(unsigned int x){++un;return x;}
unsigned long long wide_rhs(unsigned long long x){if(wn<2)log[wn]=x;++wn;return x;}
int main(void){
    if(signed_source(0x100000000UL,-3)!=(0x100000000UL^(unsigned long)-3)||sn!=1)return 1;
    if(unsigned_source(0x100000001UL,0xffffffffu)!=0xffffffffffffffffUL||un!=1)return 2;
    if(nested(9L,2ULL,3u)!=15L||un!=2)return 3;
    if(signed_result_x(9L,1ULL)!=0 || signed_result_m(9L,1ULL)!=0)return 4;
    if(values_once(0UL)!=0x100000000ULL||wn!=2||log[0]!=0x100000000ULL||log[1]!=3ULL)return 5;
    return 0;
}
'''
narrow = admit('dword', b'''
int index_once(int);
int dword_rhs(int);
int narrow_index(int i){
    int a[2]; a[0]=53; a[1]=30;
    int r=(a[index_once(i)]^=dword_rhs(7));
    return a[0]+a[1]+r;
}
int dword_all(int i){
    i+=1;i-=2;i*=3;i/=2;i%=17;i|=3;i&=15;i^=2;i<<=2;i>>=1;
    return i;
}
''', legacy=True)
dword_driver = b'''
int narrow_index(int),dword_all(int);
static int in,rn;
int index_once(int i){++in;return i;}
int dword_rhs(int x){++rn;return x;}
int main(void){return narrow_index(1)!=103||in!=1||rn!=1||dword_all(7)!=18;}
'''
write(out, {'effect-driver.c': effect_driver, 'dword-driver.c': dword_driver,
            'double-driver.c': b'unsigned long f(unsigned long);int main(void){return f(0x100000000UL)!=0x200000000UL;}\n'})
for d, driver in ((effects, 'effect-driver'), (narrow, 'dword-driver'), (tiny, 'double-driver')):
    run([*ref, '-O2', '-c', driver + '.c'])
    link(d, driver)

# Record exact prior physical diagnostics and prove error publication is
# atomic at the CLI, then replay those positions on the same real Worker.
limit = '64-bit integer operation outside scalar transport'
writable = 'assignment needs a writable lvalue'
checks = [
    (f'other-{i}', f'long f(long x){{x{op}2@;return x;}}', limit, 0)
    for i, op in enumerate(('+=', '-=', '/=', '%=', '&=', '|=', '<<=', '>>='))]
checks += [
    ('dword-xor', 'int f(int x,long y){x^=y@;return x;}', limit, 0),
    ('dword-mul', 'int f(int x,long y){x*=y@;return x;}', limit, 0),
    ('readonly-xor', 'long f(long y){const long x=8;x^=y@;return x;}', writable, 1),
    ('readonly-mul', 'long f(long y){const long x=8;(x)*=y@;return x;}', writable, 1),
    ('non-lvalue', 'long f(long x){(x+1L)^=3@;return x;}', writable, 1),
    ('void-rhs', 'void supply(void);long f(long h){h^=supply()@;return h;}', limit, 1),
    ('pair-rhs', 'struct P{int a,b;};struct P supply(void);long f(long h){h*=supply()@;return h;}',
     limit, 1),
    ('rhs-first', 'long f(long x){const long y=x;y^=@unknown;return y;}', 'unknown variable', 1),
    ('malformed-rhs', 'long f(long x){x*=@;return x;}', 'unsupported or missing expression', 1),
    ('wide-cast', 'long f(long x){return @(long)x;}', '64-bit integer casts are outside scalar transport', 0),
    ('wide-global', 'long @x;long f(void){x^=1L;return x;}', 'only int/unsigned scalar global data is supported', 0),
    ('wide-array', 'long f(int i){long @x[1];x[i]*=7;return x[i];}',
     'arrays of 64-bit integers are outside scalar transport', 0),
    ('pointer-target', 'long f(long @*p){*p*=7;return *p;}', 'expected closing parenthesis', 0),
]
# The first admitted compound is itself a non-lvalue, even in parentheses.
new_invalid = ('result-not-lvalue', 'long f(long x){(x^=1)=2@;return x;}', writable, 1)
held, held_dep = stock_bits, (inc / 'unit.d').read_bytes()
for name, marked, reason, gcc_status in [*checks, new_invalid]:
    at = marked.index('@')
    body = marked.replace('@', '').encode()
    # Reuse an already supported quote include and physical CRLF.
    files = {'unit.c': b'#include "bad.h"\r\n', 'bad.h': b'// mapped\r\n' + body + b'\r\n'}
    d = out / name
    args = ['-c', '-MMD', 'unit.c']
    if a.and_baseline and name == 'other-4':
        archive = d / 'pre-and'
        write(archive, {**files, 'unit.o': held, 'unit.d': held_dep})
        before = run([a.and_baseline.resolve(), *args], archive, status=1, settings=strict)
        assert not before.stdout and before.stderr == f'bad.h:2:{at+1}: error: {reason}\n'.encode()
        assert (archive / 'unit.o').read_bytes() == held and (archive / 'unit.d').read_bytes() == held_dep
        write(archive, {'old.err': before.stderr})
        crossing = admit(name, files['unit.c'], {'bad.h': files['bad.h']})
        assert audit_updates(crossing / 'unit.o', {'f': '&'}) == {'^':0, '*':0, '&':1}
        write(out, {'and-crossing-driver.c': b'long f(long);int main(void){return f(0x100000003L)!=2||f(0x100000001L)!=0;}\n'})
        run([*ref, '-O2', '-c', 'and-crossing-driver.c'])
        link(crossing, 'and-crossing-driver')
        continue
    write(d, {**files, 'unit.o': held, 'unit.d': held_dep})
    diag = run([cli, *args], d, status=1, settings=strict)
    assert not diag.stdout
    if name != new_invalid[0]:
        before = run([old, *args], d, status=1, settings=strict)
        assert diag.stderr == before.stderr and not before.stdout, (name, diag.stderr, before.stderr)
    f, line, col, found = diag.stderr.decode().rstrip('\n').split(':', 3)
    assert f == 'bad.h' and line == '2' and found.startswith(' error: '), (name, diag.stderr)
    assert int(col) == at+1 and found == ' error: ' + reason, (name, diag.stderr)
    assert held == (d / 'unit.o').read_bytes() and held_dep == (d / 'unit.d').read_bytes()
    assert not list(d.glob('.cozaic-*.tmp'))
    run([*ref, '-fsyntax-only', 'unit.c'], d, status=gcc_status)
    rows.append(dict(name=name, inputs=list(files), phase='object',
                     error=dict(file=f, line=int(line), column=int(col), reason=found[8:])))

admissions = int(bool(a.and_baseline))
receipt = dict(fixtures=len(rows), rejected=len(checks)+1-admissions, exactPriorRejections=len(checks)-admissions,
               rankOperatorPairs=len(function_updates), definedMatrixCases=defined,
               omitted=omitted, originalSource=digest(authentic), originalMixELF=digest(stock_bits),
               editedMixELF=digest(change_bits), testedMixWords=len(words), oneHot=64, mixed=513,
               updates={'mix': mix_counts, 'matrix': matrix_counts, 'effects': effect_counts},
               localDirectCall=dict(offset=direct, displacement=disp, callee=local_target),
               retainedDwordELF=digest((narrow / 'unit.o').read_bytes()),
               mixedGCCDirections=True, make='4.4.1', pinnedGCC=version)

def line_gate(previous, tokenizer):
    initial = len(rows)
    w = word.splitlines(keepends=True)
    line_real = b''.join(w[i-1] for i in (10,12,14,16,23,*range(28,32),*range(82,90))) +\
        b'int line_entry(const u8 *p, u32 n) { return line_in(p,n); }\n'
    assert (len(line_real),digest(line_real)) == (637,'5a39b89727d75c57874d0f7cadd75d85b209daaedf88db6c92559f4719a92f08')
    args = ['-MMD','-c','unit.c']
    prior = out/'line-predecessor'
    write(prior, {'unit.c':line_real})
    err = run([previous,*args],prior,status=1,settings=strict)
    assert not err.stdout and err.stderr == f'unit.c:13:52: error: {limit}\n'.encode()
    assert not list(prior.glob('unit.[od]'))
    write(prior,{'old.err':err.stderr,'unit.o':held,'unit.d':held_dep})
    assert run([previous,*args],prior,status=1,settings=strict).stderr==err.stderr
    assert (prior/'unit.o').read_bytes()==held and (prior/'unit.d').read_bytes()==held_dep
    q = b'#include "subject.h"\r\n'
    crlf = lambda b:b.replace(b'\n',b'\r\n')
    location = (b'u64 w = ld64', 'subject.h', 12, 5)
    left = admit('line-original',line_real)
    assert (left/'unit.i').read_bytes()==run([previous,'-E','-P','unit.c'],prior,settings=strict).stdout
    header = admit('line-header',q,{'subject.h':crlf(line_real)},locate=location)
    edit = line_real.replace(b'c &= ~0ull >> (64 - 8 * (n - i));',b'{}')
    assert edit!=line_real
    revised = admit('line-edited',q,{'subject.h':crlf(edit)},locate=location)
    line_elf = (left/'unit.o').read_bytes()
    assert line_elf==(header/'unit.o').read_bytes()!=(revised/'unit.o').read_bytes()
    def tokens(raw):
        write(prior,{'tokens.i':raw})
        r=run([tokenizer,'-fsyntax-only','-x','cpp-output','-Xclang','-dump-tokens','tokens.i'],prior)
        vec=r.stderr.splitlines()
        assert all(b'\tLoc=<' in t for t in vec)
        return [t.split(b'\t',1)[0] for t in vec if not t.startswith(b'eof ')]
    native_tokens=tokens((left/'unit.i').read_bytes())
    assert len(native_tokens)==199 and native_tokens==tokens(run([*ref,'-E','-P','unit.c'],left).stdout)
    assert audit_updates(left/'unit.o',{'line_in':'&'})=={'^':0,'*':0,'&':1}
    code, decoded, funcs, sections, syms, rel = text(left/'unit.o')
    assert next(s for s in sections if s['name']=='.symtab')['info']==5
    assert not rel and [(s['name'],s['bind']) for s in syms if s['type']==2]==[
        ('ld64',0),('zeros',0),('line_in',0),('line_entry',1)]
    def targets(name):
        return [at+5+int.from_bytes(code[at+1:at+5],'little',signed=True)
                for at,(n,_) in decoded.items() if n==5 and code[at]==0xe8 and includes(funcs[name],at,n)]
    assert targets('line_in')==[funcs[k]['value'] for k in ('ld64','zeros','zeros')]
    assert targets('line_entry')==[funcs['line_in']['value']]
    and_at,=[at for at,(n,op) in decoded.items() if n==3 and op=='and rax,rcx' and includes(funcs['line_in'],at,n)]

    bridge=b'''
typedef unsigned long u64;
typedef unsigned int u32;
u32 provided_mask(u32);
u64 and_u32(u64 x,u32 mask){return x &= mask;}
long long and_i32(long long x,int mask){return (x &= mask);}
int and_rank(long x,unsigned long long mask,long long probe){
    return (x &= mask) < probe;
}
u64 and_nested(u64 x,u64 y,u32 m){
    x &= (y ^= provided_mask(m));
    return x ^ y;
}
'''
    distinct=admit('line-bridge',bridge)
    assert audit_updates(distinct/'unit.o',{'and_u32':'&','and_i32':'&','and_rank':'&','and_nested':'^&'})=={'^':1,'*':0,'&':4}
    _, ops, funcs2, _, syms2, rel2=text(distinct/'unit.o')
    assert [(syms2[info>>32]['name'],info&0xffffffff,add) for _,info,add in rel2]==[('provided_mask',4,-4)]
    for name,op in (('and_i32','movsxd rax,DWORD PTR'),('and_rank','setl al'),('and_nested','mov eax,eax')):
        assert any(a.startswith(op) and includes(funcs2[name],pc,n) for pc,(n,a) in ops.items()), (name,op)

    driver='line-driver.o'
    run([*ref,f'--sysroot={root}','-O2','-Wall','-Wextra','-Werror','-c',here/'line-in-driver.c','-o',driver])
    stdout=b'76342 defined line cases, 256 typed mask/effect tuples; all bytes and aliases OK\n'
    write(out,{'line-expected.stdout':stdout})
    for d in (left,distinct):
        run([*ref,'-O2','-Wall','-Wextra','-Werror','-c','unit.c','-o','gcc2.o'],d)
    links=[]
    def line_link(name,first,second,*,argv=(),status=0):
        parts=[first,second]
        exe=out/('app-line-'+name)
        run([ld,driver,*['/'.join(x) for x in parts],'-o',exe])
        r=run([exe,*argv],status=status)
        assert not r.stderr and r.stdout==(b'' if status else stdout)
        if any(f=='unit.o' for _,f in parts):
            links.append(dict(name=name,parts=parts,args=argv,status=status))
    for x,y in itertools.product(('unit.o','gcc.o','gcc2.o'),repeat=2):
        line_link(f'{x}-{y}',('line-original',x),('line-bridge',y))
    line_link('edited',('line-edited','unit.o'),('line-bridge','unit.o'),argv=('edited',))
    line_link('defined-mutation',('line-edited','unit.o'),('line-bridge','unit.o'),status=5)
    write(out,{'line-links.json':(json.dumps(links,indent=2)+'\n').encode()})
    with tempfile.TemporaryDirectory(prefix='cozaic-line-in-') as tmp:
        d=Path(tmp)
        write(d,{'unit.c':q,'subject.h':crlf(line_real),'bridge.c':bridge,driver:(out/driver).read_bytes()})
        (d/'Makefile').write_text('''app: unit.o bridge.o line-driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d bridge.d
''')
        for f in d.iterdir():os.utime(f,(1700000000,1700000000))
        cmd=[make,'-rR','--no-print-directory','app',f'COZAIC={cli}',f'LINKER={ld}']
        products=('app','unit.o','bridge.o','line-driver.o')
        run(cmd,d)
        assert run(['./app'],d).stdout==stdout
        for ep,changed in ((1700000001,True),(1700000003,False)):
            for name in products:os.utime(d/name,(ep,ep))
            run([*cmd,'-q'],d)
            write(d,{'subject.h':crlf(edit if changed else line_real)})
            os.utime(d/'subject.h',(ep+1,ep+1))
            run([*cmd,'-q'],d,status=1)
            run(cmd,d);run([*cmd,'-q'],d)
            assert run(['./app',*(['edited'] if changed else [])],d).stdout==stdout
            assert {n for n in products if (d/n).stat().st_mtime_ns!=ep*10**9}=={'app','unit.o'}
            assert (d/'unit.d').read_bytes()==b'unit.o: unit.c subject.h\n'
            assert (d/'unit.o').read_bytes()==((revised if changed else left)/'unit.o').read_bytes()

    def fail(name,marked,reason,*,now=None):
        d=out/('line-'+name)
        body=marked.replace('@','')
        file=b'// mapped\r\n'+body.encode()+b'\r\n'
        files={'unit.c':b'#include "bad.h"\r\n','bad.h':file}
        write(d,{**files,'unit.o':held,'unit.d':held_dep})
        before = (marked.index('@')+1,reason)
        after = (now.index('@')+1,writable) if now else before
        assert not now or now.replace('@','')==body
        for comp,(col,msg),name in ((previous,before,'old.err'),(cli,after,'new.err')):
            err=run([comp,*args],d,status=1,settings=strict)
            assert not err.stdout and err.stderr==f'bad.h:2:{col}: error: {msg}\n'.encode(),(d,err.stderr)
            assert (d/'unit.o').read_bytes()==held and (d/'unit.d').read_bytes()==held_dep
            assert not list(d.glob('.cozaic-*.tmp'))
            write(d,{name:err.stderr})
        rows.append(dict(name=d.name,inputs=list(files),phase='object',
                         error=dict(file='bad.h',line=2,column=after[0],reason=after[1])))
    cases=[
     ('const','long f(long y){const long x=8;(x)&=y@;return x;}',writable),
     ('non-lvalue','long f(long x){(x+1L)&=3@;return x;}',writable),
     ('void','void supply(void);long f(long h){h&=supply()@;return h;}',limit),
     ('pair','struct P{int a,b;};struct P supply(void);long f(long h){h&=supply()@;return h;}',limit),
     ('pointer','long f(long h,const unsigned char *p){h&=p@;return h;}',limit),
     ('u16','long f(long h,unsigned short p){h&=p@;return h;}',limit),
     ('first-rhs','long f(long x){const long y=x;y&=@unknown;return y;}','unknown variable'),
     ('missing-rhs','long f(long x){x&=@;return x;}','unsupported or missing expression'),
     ('narrow-lhs','int f(int x,long y){x&=y@;return x;}',limit),
     ('narrow-index','int f(int i,long y){int x[2];x[0]=7;x[i]&=y@;return x[0];}',limit),
     ('wide-array','long f(int i){long @x[1];x[i]&=7;return x[i];}','arrays of 64-bit integers are outside scalar transport'),
     ('wide-global','long @x;long f(void){x&=1L;return x;}','only int/unsigned scalar global data is supported'),
     ('wide-ptr','long f(long @*p){*p&=7;return *p;}','expected closing parenthesis'),
     ('wide-cast','long f(long x){x&=@(long)x;return x;}','64-bit integer casts are outside scalar transport'),
     ('wide-restricted-or','long f(long x){x|=2@;return x;}',limit),
     ('wide-restricted-div','long f(long x){x/=3@;return x;}',limit),
     ('non-lvalue-result','long f(long x){(x&=2@)=3;return x;}',limit),
    ]
    for name,src,why in cases:
        if name=='non-lvalue-result':
            fail(name,src,why,now='long f(long x){(x&=2)=3@;return x;}')
        else:
            fail(name,src,why)
    return dict(fixtures=len(rows)-initial,rejections=len(cases),originalBytes=len(line_real),
                sourceSHA=digest(line_real),ppTokens=len(native_tokens),objectSHA=digest(line_elf),
                elfBytes=len(line_elf),textBytes=len(code),localCalls=4,relocations=len(rel),
                andOffset=and_at,andBytes=3,andInstructions=1,definedLine=76342,
                typedEffects=256,linkMatrix=9,pureGcc=4,workerLinks=len(links),
                oldExact=len(cases)-1,archivedNonLvalue=True,oldNegativeAdmission=True,
                selectiveMake=True,definedMutation=True)

if a.and_baseline:
    receipt['line']=line_gate(a.and_baseline.resolve(),a.tokenizer.resolve())

(out / 'manifest.json').write_text(json.dumps(rows, indent=2)+'\n')
(out / 'native.json').write_text(json.dumps(receipt, indent=2)+'\n')
print(json.dumps(receipt))
