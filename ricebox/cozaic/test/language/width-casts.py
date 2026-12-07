#!/usr/bin/env python3
"""Explicit C11 integer width casts on original zoxide sources and ABI."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import random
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
a = p.parse_args()
cli, old, root, out = (getattr(a, k).resolve() for k in
                       ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {**os.environ, 'LC_ALL':'C', 'SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS',
          'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(k, None)
strict = {**env, 'PATH':''}


def run(args, cwd=out, *, status=0, settings=env):
    r = subprocess.run(list(map(str, args)), cwd=cwd, env=settings,
                       capture_output=True, timeout=30)
    assert r.returncode == status, (args, r.returncode, r.stdout, r.stderr)
    return r


def sha(blob):
    return hashlib.sha256(blob).hexdigest()


def write(d, files):
    d.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        path = d / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


gcc, make = (root / 'usr/bin' / n for n in ('gcc', 'make'))
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
assert (version, target) == ('16.2.0', 'x86_64-alpine-linux-musl')
assert run([make, '--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors']
ld = env.get('CC_LINKER', 'cc')
rows = []
links = []


def admit(name, source, include=None, locations=()):
    d = out / name
    files = {'unit.c': source, **(include or {})}
    write(d, files)
    args = ['-E', '-P', 'unit.c']
    pp = run([cli, *args], d, settings=strict).stdout
    assert pp == run([old, *args], d, settings=strict).stdout
    (d / 'unit.i').write_bytes(pp)
    run([cli, '-MMD', '-c', 'unit.c'], d, settings=strict)
    run([*ref, '-O0', '-fno-inline', '-MMD', '-MT', 'unit.o', '-MF', 'gcc.d',
         '-c', 'unit.c', '-o', 'gcc.o'], d)
    dep = ('unit.o: ' + ' '.join(files) + '\n').encode()
    assert (d / 'unit.d').read_bytes() == dep == (d / 'gcc.d').read_bytes()
    row = dict(name=name, inputs=list(files), pp='unit.i', object='unit.o')
    if locations:
        row['locate'] = [offset for offset, _ in locations]
        row['locations'] = [pos for _, pos in locations]
    rows.append(row)
    return d


def link(d, driver, argv=(), expected=0):
    for obj in ('unit.o', 'gcc.o'):
        app = 'app-' + obj.removesuffix('.o')
        run([ld, out / (driver + '.o'), obj, '-o', app], d)
        run(['./' + app, *argv], d, status=expected)
    links.append(dict(case=d.name, driver=driver, argv=list(argv), status=expected))


def text(o):
    raw, sections, symbols, relocations = read_et_rel(o)
    sec = next(s for s in sections if s['name'] == '.text')
    code = section_bytes(raw, sec)
    functions = {s['name']: s for s in symbols if s['type'] == 2 and s['section'] == sec['index']}
    insn = decode_text(o, code)
    ops = {name: [(at, n, op) for at, (n, op) in insn.items() if includes(f, at, n)]
           for name, f in functions.items()}
    return code, ops, functions, sections, symbols, relocations


ricebox = here.parents[2]
word = (ricebox / 'toolchain/word.h').read_bytes()
zoxide = (ricebox / 'you/zoxide/zoxide.c').read_bytes()
assert sha(word) == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
assert sha(zoxide) == '759240cb78f6886557e1fcb3716fbc1f1061512fdb5fc7f40c07b9b20e97801a'
u64, u32, mix, sum_of = word[431:458], word[476:502], zoxide[8153:8260], zoxide[8927:9056]
assert [sha(b) for b in (u64, u32, mix, sum_of)] == [
    '2cc8054d3c3ec954b2aaca0bd69ee75a394a153f623e33ec83b08ef1e4b57976',
    '03fde72b6fdddf5851b07e1b830235b9e46023d86ea857ef2a3559f3883decb5',
    'b5cdcb6938d20526d0611df9bc4642e54ba018da63713ffc49ce8d5ac2a8167c',
    '49e4a2bc8ad071218a270fa7c8d52657edcc686334d52bf542bc3d10be81d7c3']
entry = b'u32 entry(u64 h,u32 n,u32 rank,u32 last){return sum_of(h,n,rank,last);}\n'
header = u64 + u32 + mix + sum_of
authentic = header + entry
assert len(authentic) == 361
assert sha(authentic) == '10ccdf7f1ca988102482aeeafd4ad7292e952ca26c64f77311c256869e11828d'
width_error = '64-bit integer casts are outside scalar transport'
hist = out / 'historical'
write(hist, {'unit.c': authentic})
err = run([old, '-MMD', '-c', 'unit.c'], hist, status=1, settings=strict)
assert not err.stdout and err.stderr == f'unit.c:10:24: error: {width_error}\n'.encode()
assert not list(hist.glob('unit.[od]'))
cast_locs = [(230, 10), (244, 24), (271, 51)]
assert [authentic[o:o+5] for o, _ in cast_locs] == [b'(u32)', b'(u64)', b'(u64)']
stock = admit('sum', authentic, locations=[
    (offset, dict(file='unit.c', line=10, column=col)) for offset, col in cast_locs])
code, ops, functions, sections, symbols, rels = text(stock / 'unit.o')
assert next(s for s in sections if s['name'] == '.symtab')['info'] == 4
assert [(s['name'], s['bind']) for s in symbols[2:]] == [('mix', 0), ('sum_of', 0), ('entry', 1)]
assert list(functions) == ['mix', 'sum_of', 'entry'] and not rels
direct = []
for caller, callee in [('sum_of', 'mix'), ('entry', 'sum_of')]:
    at, = [at for at, n, _ in ops[caller] if n == 5 and code[at] == 0xe8]
    disp, = struct.unpack_from('<i', code, at + 1)
    assert at + 5 + disp == functions[callee]['value']
    direct.append(dict(caller=caller, callee=callee, offset=at, displacement=disp))
assert [k for _, _, k in ops['sum_of'] if k.startswith('shl ')] == ['shl rax,0x20', 'shl rax,0x30']
assert [at for at, _, k in ops['sum_of'] if k == 'mov eax,eax'] == [direct[0]['offset'] + 5]
assert sum(k.startswith('mov eax,DWORD PTR [rbp') for _, _, k in ops['sum_of']) == 3
src = b'#include "sum.h"\n' + entry
assert header.count(b'0xd6e8feb86659fd93') == 1
edited_header = header.replace(b'0xd6e8feb86659fd93', b'0xd6e8feb86659fd95')
b0 = admit('header', src, {'sum.h': header})
b1 = admit('edited', src, {'sum.h': edited_header})
original_o = (stock / 'unit.o').read_bytes()
edited_o = (b1 / 'unit.o').read_bytes()
assert original_o == (b0 / 'unit.o').read_bytes() != edited_o


def oracle(h, n, rank, last, multiplier):
    x = (h ^ (rank*2**32 + last) ^ (n*2**48)) % 2**64
    g = x ^ (x // 2**32)
    product = g*multiplier % 2**64
    return (product ^ (product // 2**32)) % 2**32


rng = random.Random(0x51cb41df)
widths = [64, 32, 32, 32]
basis = [tuple(1 << bit if i == field else 0 for i in range(4))
         for field, width in enumerate(widths) for bit in range(width)]
edges = [(0,0,0,0), (2**64-1, 2**32-1, 2**32-1, 2**32-1),
         (0x80000000ffffffff, 0x1fffe, 0x80000000, 0xffffffff)]
mixed = [tuple(rng.getrandbits(w) for w in widths) for _ in range(513)]
cases = edges + basis + mixed
assert len(set(cases)) == len(cases)
cols = []
for x in cases:
    values = [*x, *(oracle(*x, c) for c in (0xd6e8feb86659fd93, 0xd6e8feb86659fd95))]
    cols.append('{' + ','.join(map(lambda v: hex(v)+'ULL', values)) + '},\n')
sum_driver = u64+u32+('''
_Static_assert(sizeof(long)==8 && sizeof(long long)==8 && sizeof(int)==4,"LP64");
u32 entry(u64,u32,u32,u32);
static const struct Row {u64 h; u32 n,r,l,base,edit;} vector[]={
''' + ''.join(cols) + '''};
int main(int argc,char**argv){(void)argv;
    for(unsigned i=0;i<sizeof(vector)/sizeof(vector[0]);++i){
        struct Row v=vector[i]; u32 expect=argc>1?v.edit:v.base;
        if(entry(v.h,v.n,v.r,v.l)!=expect)return 1;
        if(entry(v.h,v.n^0xffff0000u,v.r,v.l)!=expect)return 2;
    }
    return 0;
}
''').encode()
write(out, {'sum-driver.c':sum_driver})
run([*ref, '-O2', '-c', 'sum-driver.c'])
link(stock,'sum-driver')
link(b1,'sum-driver',['changed'])
link(b1,'sum-driver',expected=1)

with tempfile.TemporaryDirectory(prefix='cozaic-width-casts-make-') as tmp:
    d=Path(tmp)
    write(d, {'unit.c':src,'sum.h':header,'driver.c':sum_driver,
              'independent.c':b'int independent(void){return 19;}\n'})
    (d/'Makefile').write_text('''app: unit.o independent.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -MMD -c $<
independent.o: independent.c
	$(COZAIC) -MMD -c $<
driver.o: driver.c
	$(GCC) -c $< -o $@
-include unit.d independent.d
''')
    for f in d.iterdir():
        os.utime(f,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),'LINKER='+ld,
         'GCC='+' '.join(map(str,[*ref,'-O2']))]
    run(cmd,d);run(['./app'],d);run([*cmd,'-q'],d)
    assert (d/'unit.o').read_bytes()==original_o
    for i,data,obj,args in ((1,edited_header,edited_o,['edited']), (3,header,original_o,[])):
        epoch=1700000000+i
        outputs=('app','unit.o','independent.o','driver.o')
        for f in outputs:
            os.utime(d/f,(epoch,epoch))
        (d/'sum.h').write_bytes(data);os.utime(d/'sum.h',(epoch+1,epoch+1))
        run([*cmd,'-q'],d,status=1);run(cmd,d);run(['./app',*args],d);run([*cmd,'-q'],d)
        assert {f for f in outputs if (d/f).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
        assert (d/'unit.o').read_bytes()==obj and (d/'unit.d').read_bytes()==b'unit.o: unit.c sum.h\n'

# Complete nominal type crossing matrix; out-of-range signed
# narrowing is checked separately against pinned GCC, not ISO C11.
types = ['int','unsigned int','long','unsigned long','long long','unsigned long long']
alias = ['I','U','L','UL','LL','ULL']
td = '\n'.join('typedef '+t+' '+a+';' for t,a in zip(types,alias))+'\n'
val = [
    [0,1,-1,-2**31,2**31-1],
    [0,1,2**31,2**32-1],
    [0,1,-1,-2**31,2**31-1,2**31,2**32+1,-2**63,2**63-1],
    [0,1,2**31-1,2**31,2**32-1,2**32,2**33-1,2**64-1],
    [0,1,-1,-2**31,2**31-1,-2**31-1,2**32+1,-2**63,2**63-1],
    [0,1,2**31-1,2**31,2**32-1,2**32,2**64-1],
]


def cvalue(v, t):
    if t%2:
        return hex(v)+'ULL'
    return '(-9223372036854775807LL-1)' if v==-2**63 else str(v)+'LL'


def converted(v, t):
    bits = 32 if t < 2 else 64
    n = v % 2**bits
    return n if t%2 or n < 2**(bits-1) else n - 2**bits


decls, explicit, implicit = [],td,td
checks=[[],[]]
for s in range(6):
    for t in (range(2,6) if s<2 else range(2)):
        A,B = (alias[t], types[s]) if (s+t)%2 else (types[t], alias[s])
        proto = f'{A} cast_{s}{t}({B} x)'
        explicit += proto+'{return ('+A+')x;}\n'
        implicit += proto+'{return x;}\n'
        decls.append(proto+';')
        for x in val[s]:
            projection=t==0 and not -2**31<=x<2**31
            r=converted(x,t)
            checks[projection].append(f'if(cast_{s}{t}({cvalue(x,s)})!={cvalue(r,t)})return 3;')
matrix=admit('matrix',explicit.encode())
write(matrix,{'implicit.c':implicit.encode()})
run([old,'-MMD','-c','implicit.c'],matrix,settings=strict)
assert (matrix/'unit.o').read_bytes()==(matrix/'implicit.o').read_bytes()
code, ops, _, _, _, rels = text(matrix/'unit.o')
assert not rels
for func, body in ops.items():
    # Signed widening consumes one fused MOVSXD; all other slot
    # conversions one low dword MOV, never a redundant register move.
    want='movsxd rax,DWORD PTR [rbp' if func[-2]=='0' else 'mov eax,DWORD PTR [rbp'
    leave, = [i for i, (_, _, op) in enumerate(body) if op=='leave']
    at,n,op = body[leave-1]
    assert op.startswith(want), (func,body)
    assert code[at:at+(3 if func[-2]=='0' else 2)]==(b'\x48\x63\x85' if func[-2]=='0' else b'\x8b\x85')
driver=td+'\n'.join(decls)+'''
int main(int argc,char**argv){(void)argv;
'''+'\n'.join(checks[0])+'''
if(argc>1){
'''+'\n'.join(checks[1])+'\n}return 0;}\n'
write(out,{'matrix-driver.c':driver.encode()})
run([*ref,'-O2','-c','matrix-driver.c'])
link(matrix,'matrix-driver')
link(matrix,'matrix-driver',['pinned-signed-projection'])
matrix_portable, matrix_pinned = map(len, checks)

# Opposite-width ordering, old dword views of a canonical projection,
# and once-only calls in RHS, call args, local values and short circuit.
contexts = b'''
int si(int); unsigned int ui(unsigned int); unsigned long ul(unsigned long);
unsigned long join(unsigned long,unsigned long);
unsigned long direct(unsigned long x){return x;}
unsigned long round_width(unsigned long x){return (unsigned long)(unsigned int)x;}
unsigned long through_unsigned(int x){return (unsigned long)(unsigned int)x;}
unsigned long through_signed(int x){return (unsigned long)x;}
long through_pinned(unsigned int x){return (long)(int)x;}
int re_view(unsigned long x){return (int)(unsigned int)x;}
int signed_narrow(long x){return (int)x<0;}
int signed_wide(int x){return (long)x<0;}
int unsigned_wide(int x){return (unsigned long)x<0;}
long assign_wide(int x){return (long)(x=7);}
long choose_wide(int q,int x){return (long)(q?x:1);}
long call_sign(int x){return (long)si(x);}
unsigned long call_zero(unsigned int x){return (unsigned long)ui(x);}
unsigned int call_low(unsigned long x){return (unsigned int)ul(x);}
unsigned long nested_update(unsigned long x,int y){x^=(unsigned long)si(y);return x;}
unsigned long transfer(unsigned long x){
    unsigned int a=(unsigned int)ul(x);
    unsigned long b; b=(unsigned long)a;
    return join((unsigned long)ui(a),b);
}
int observe(unsigned long x,int enabled){return enabled && (unsigned int)ul(x);}
'''
ctx=admit('contexts',contexts)
code,ops,functions,_,symbols,rels=text(ctx/'unit.o')
expect={'call_sign':['si'],'call_zero':['ui'],'call_low':['ul'],
        'nested_update':['si'],'transfer':['ul','ui','join'],'observe':['ul']}
maps={}
for at,info,addend in rels:
    caller,=[f for f,s in functions.items() if includes(s,at,4)]
    assert info & 0xffffffff == 4 and addend==-4 and code[at-1]==0xe8
    maps.setdefault(caller,[]).append(symbols[info>>32]['name'])
assert maps==expect
for f, instruction, encoding in (('call_sign','movsxd rax,eax',b'\x48\x63\xc0'),
                                  ('call_zero','mov eax,eax',b'\x89\xc0'),
                                  ('call_low','mov eax,eax',b'\x89\xc0')):
    match,=[(at,n) for at,n,op in ops[f] if op==instruction]
    assert code[match[0]:sum(match)]==encoding,(f,ops[f])
    prev=[at for at,n,_ in ops[f] if at+n==match[0]][0]
    assert code[prev]==0xe8
ctx_driver = b'''
unsigned long direct(unsigned long),round_width(unsigned long);
unsigned long through_unsigned(int),through_signed(int);
long through_pinned(unsigned int);
int re_view(unsigned long),signed_narrow(long),signed_wide(int),unsigned_wide(int);
long assign_wide(int),choose_wide(int,int),call_sign(int);
unsigned long call_zero(unsigned int),nested_update(unsigned long,int),transfer(unsigned long);
unsigned int call_low(unsigned long); int observe(unsigned long,int);
static int s,u,w,j;
int si(int x){++s;return x;}
unsigned int ui(unsigned int x){++u;return x;}
unsigned long ul(unsigned long x){++w;return x;}
unsigned long join(unsigned long a,unsigned long b){++j;return a==b?a:17;}
int main(void){
    unsigned long a=0x100000000UL,b=0x1ffffffffUL;
    if(direct(a)!=a||round_width(a)!=0||direct(b)!=b||round_width(b)!=0xffffffffUL)return 1;
    if(through_signed(-1)!=0xffffffffffffffffUL||through_unsigned(-1)!=0xffffffffUL)return 2;
    if(through_pinned(0xffffffffu)!=-1L||re_view(0x200000007UL)!=7)return 3;
    if(!signed_narrow(-5L)||!signed_wide(-1)||unsigned_wide(-1)||signed_wide(1))return 4;
    if(assign_wide(-19)!=7||choose_wide(1,-9)!=-9||choose_wide(0,-9)!=1)return 5;
    if(call_sign(-77)!=-77||s!=1||call_zero(0xffffffffu)!=0xffffffffUL||u!=1)return 6;
    if(call_low(0x133333334UL)!=0x33333334u||w!=1)return 7;
    if(nested_update(a,-1)!=(a^0xffffffffffffffffUL)||s!=2)return 8;
    if(transfer(b)!=0xffffffffUL||w!=2||u!=2||j!=1)return 9;
    if(observe(b,0)||w!=2||observe(a,1)||w!=3||!observe(b,1)||w!=4)return 10;
    return 0;
}
'''
write(out,{'context-driver.c':ctx_driver})
run([*ref,'-O2','-c','context-driver.c'])
link(ctx,'context-driver')

# Each intentionally migrated negative is archived against this exact
# predecessor at its old physical opening paren, then linked positively.
migrations=[
 ('long-cast','long f(int x){return @(long)x;}','long f(int);', 'f(-7)!=-7'),
 ('narrow-cast','int f(long x){return @(int)x;}','int f(long);','f(0x100000007L)!=7'),
 ('long-long-cast','long long f(int x){return @(long long)x;}','long long f(int);','f(-9)!=-9'),
 ('compare-cast','int f(int x){return @(long)x!=0;}','int f(int);','!f(-1)||f(0)'),
]
for name, marked, proto, check in migrations:
    raw = marked.replace('@','').encode()
    source, files = raw+b'\n', None
    past_name, where = 't.c', 't.c:1'
    if name=='long-long-cast':
        source=b'// preceding physical line\r\n'+raw+b'\r\n'
        past_name,where='unit.c','unit.c:2'
    if name in ('long-cast','narrow-cast'):
        source=b'#include "boundary.h"\n'
        files={'boundary.h':b'// preceding line\r\n'+raw+b'\r\n'}
        past_name,where='boundary.c','boundary.h:2'
    d=admit(name,source,files)
    write(d,{past_name:source})
    past=run([old,'-c',past_name,'-MMD','-o','historical.o'],d,status=1,settings=strict)
    assert past.stderr==f'{where}:{marked.index("@")+1}: error: {width_error}\n'.encode()
    assert not past.stdout and not list(d.glob('historical.[od]'))
    (d/'history.err').write_bytes(past.stderr)
    write(out,{name+'-driver.c':(proto+' int main(void){return '+check+';}\n').encode()})
    run([*ref,'-O2','-c',name+'-driver.c'])
    link(d,name+'-driver')

deep = '(int)(long)'*47
d=admit('nest-fit',f'int f(int x){{return {deep}x;}}\n'.encode())
write(out,{'nest-driver.c':b'int f(int); int main(void){return f(-11)!=-11;}\n'})
run([*ref,'-O2','-c','nest-driver.c']);link(d,'nest-driver')


def tree(n, leftmost):
    if n==1:
        return leftmost
    left=n//2
    return '('+tree(left,leftmost)+'+'+tree(n-left,'(long)x')+')'


# 2 leaves factors (one cast and one variable), plus 2729 adds and
# two unary nodes: 8191 in-use records. The new outer ~ needs 8192.
fit = tree(2730,'~~(long)x')
d=admit('ast-fit',f'long f(unsigned int x){{return {fit};}}\n'.encode())
write(out,{'ast-driver.c':b'long f(unsigned int); int main(void){return f(3)!=8190;}\n'})
run([*ref,'-O2','-c','ast-driver.c']);link(d,'ast-driver')

# Exact old ordinary dword-cast object remains the established route.
cast_fixture=(here.parent/'fixtures/source/cast_words.c').read_bytes()
case_files={'local/cast_words.h':(here.parent/'fixtures/source/local/cast_words.h').read_bytes()}
d=admit('old-dword',cast_fixture,case_files)
run([old,'-MMD','-c','unit.c','-o','previous.o'],d,settings=strict)
assert (d/'unit.o').read_bytes()==(d/'previous.o').read_bytes()

no_eax = 'scalar cast operand has no established 32-bit result'
bad_int = 'scalar cast requires an int or unsigned operand'
lvalue = 'assignment needs a writable lvalue'
increment = 'increment needs a writable scalar lvalue'
checks=[
 ('same-qword','long f(long x){return @(long)x;}',width_error,0),
 ('same-qword-ranks','long long f(unsigned long x){return @(long long)x;}',width_error,0),
 ('wide-void-rhs','void v(void);long f(void){return @(long)v();}',width_error,1),
 ('wide-pair-rhs','struct P{int a,b;};long f(void){return @(long)(struct P){8,9};}',width_error,1),
 ('word-void-rhs','void v(void);int f(void){return @(int)v();}',bad_int,1),
 ('word-pair-rhs','struct P{int a,b;};int f(void){return @(int)(struct P){8,9};}',bad_int,1),
 ('w-compound-literal','long f(void){return @(long){7};}',width_error,0),
 ('d-compound-literal','int f(void){return @(int){7};}','scalar compound literals are not supported',0),
 ('pointer','int f(void){return (long@*)0!=0;}','expected ) after type',0),
 ('missing-end','long f(int x){return (long @x;}','expected ) after type',1),
 ('qualifier','long f(int x){return (@const long)x;}','const-qualified automatic/parameter types outside subset',0),
 ('void-target','int f(int x){( @void)x;return 0;}','expected int, unsigned int, or declared type name',0),
 ('narrow-type','int f(long x){return (@short)x;}','narrow integer types are supported only in scalar typedef declarations',0),
 ('narrow-alias','typedef unsigned char Byte;int f(long x){return (@Byte)x;}',
  'narrow integer types are supported only in scalar typedef declarations',0),
 ('old-call','int g(int);int f(int x){return @(int)g(x);}',no_eax,0),
 ('old-assign','int f(int x){return @(int)(x=2);}',no_eax,0),
 ('old-choice','int f(int x){return @(int)(x?1:2);}',no_eax,0),
]
changes=[
 ('unknown-operand','long f(void){return %(long)@unbound;}','unknown variable',1),
 ('missing-operand','long f(void){return %(long)@;}','unsupported or missing expression',1),
 ('narrow-lvalue','int f(long x){((int)x)=2@;return 0;}',lvalue,1),
 ('wide-postfix','int f(int x){((long)x)@++;return 0;}',increment,1),
 ('narrow-prefix','int f(long x){++(int)x@;return 0;}',increment,1),
 ('wide-prefix','long f(int x){++(long)x@;return x;}','64-bit integer operation outside scalar transport',1),
 ('nest-over',f'long f(int x){{return (long){deep}@x;}}','expression nesting too deep',0),
 ('ast-over',f'long f(unsigned int x){{return ~{fit}@;}}','expression too complex',0),
]
for name, marked, reason, gcc_status in checks+changes:
    normalized=marked.replace('%','')
    at=normalized.index('@')
    raw=normalized.replace('@','').encode()
    d=out/name
    dep=(b0/'unit.d').read_bytes()
    files={'unit.c':b'#include "boundary.h"\r\n','boundary.h':b'// physical\r\n'+raw+b'\r\n'}
    write(d,{**files,'unit.o':original_o,'unit.d':dep})
    cmd=['-MMD','-c','unit.c']
    r=run([cli,*cmd],d,status=1,settings=strict)
    want=f'boundary.h:2:{at+1}: error: {reason}\n'.encode()
    assert not r.stdout and r.stderr==want,(name,r.stderr,want)
    if name in {c[0] for c in checks} or '%' in marked:
        old_want=want if '%' not in marked else f'boundary.h:2:{marked.index("%")+1}: error: {width_error}\n'.encode()
        r=run([old,*cmd],d,status=1,settings=strict)
        assert not r.stdout and r.stderr==old_want,(name,r.stderr,old_want)
    assert (d/'unit.o').read_bytes()==original_o and (d/'unit.d').read_bytes()==dep
    assert not list(d.glob('.cozaic-*.tmp'))
    run([*ref,'-fsyntax-only','unit.c'],d,status=gcc_status)
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file='boundary.h',line=2,column=at+1,reason=reason)))

result=dict(fixtures=len(rows), rejected=len(checks)+len(changes), exactPriorRejections=len(checks),
            intentionallyMigrated=len(migrations), originalSource=sha(authentic), originalELF=sha(original_o),
            editedELF=sha(edited_o), directCalls=direct, bitBasis=len(basis), mixed=len(mixed),
            sumInputs=len(cases), heldHighNMask='0xffff0000', typePairs=len(decls), portableChecks=matrix_portable,
            pinnedSignedProjections=matrix_pinned,
            dwordAndImplicitExact=True, nestCapacity=94, astCapacity=8191, gcc=version, make='4.4.1')
(out/'manifest.json').write_text(json.dumps(rows,indent=2)+'\n')
(out/'links.json').write_text(json.dumps(links,indent=2)+'\n')
(out/'native.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps(result))
