#!/usr/bin/env python3
"""One unsigned-word CTZ operation, with original tree_slot and real x86 ELF."""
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
    p.add_argument('--'+opt, required=True, type=Path)
a = p.parse_args()
cli, old, root, out = (getattr(a, k).resolve() for k in
                       ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {**os.environ, 'LC_ALL':'C', 'SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS',
          'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(k, None)
strict = {**env, 'PATH':''}


def run(argv, cwd=out, *, status=0, settings=env):
    r = subprocess.run(list(map(str, argv)), cwd=cwd, env=settings,
                       capture_output=True, timeout=30)
    assert r.returncode == status, (argv, r.returncode, r.stdout, r.stderr)
    return r


def sha(blob):
    return hashlib.sha256(blob).hexdigest()


def write(d, files):
    d.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        (d/name).write_bytes(data)


gcc, make = (root/'usr/bin'/n for n in ('gcc','make'))
version = run([gcc,'-dumpfullversion']).stdout.decode().strip()
target = run([gcc,'-dumpmachine']).stdout.decode().strip()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11','-pedantic-errors']
ld = env.get('CC_LINKER','cc')
manifest, links = [], []


def admit(name, source, include=None, *, ordinary=False, locations=(), gcc_opts=('-O0',)):
    d = out/name
    files = {'unit.c':source, **(include or {})}
    write(d, files)
    pp_args = ['-E','-P','unit.c']
    pp = run([cli,*pp_args], d, settings=strict).stdout
    assert pp==run([old,*pp_args],d,settings=strict).stdout
    (d/'unit.i').write_bytes(pp)
    run([cli,'-MMD','-c','unit.c'],d,settings=strict)
    dep = ('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==dep
    if ordinary:
        run([old,'-MMD','-c','unit.c','-o','before.o'],d,settings=strict)
        assert (d/'before.o').read_bytes()==(d/'unit.o').read_bytes()
        assert (d/'before.d').read_bytes()==dep.replace(b'unit.o:',b'before.o:',1)
    for opt in gcc_opts:
        run([*ref,opt,'-mno-bmi','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c',
             '-o','gcc'+opt[-1]+'.o'],d)
        assert (d/'gcc.d').read_bytes()==dep
    row = dict(name=name, inputs=list(files), pp='unit.i', object='unit.o')
    if locations:
        row['locate'] = [x for x,_ in locations]
        row['locations'] = [y for _,y in locations]
    manifest.append(row)
    return d


def link(d,driver,argv=(),expected=0,reference=(0,)):
    for obj in ['unit.o', *('gcc'+str(i)+'.o' for i in reference)]:
        app='app-'+obj.removesuffix('.o')
        run([ld,out/(driver+'.o'),obj,'-o',app],d)
        run(['./'+app,*argv],d,status=expected)
    links.append(dict(case=d.name,driver=driver,argv=list(argv),status=expected))


def text(o):
    raw,sections,symbols,relocs = read_et_rel(o)
    sec=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,sec)
    ins=decode_text(o,code)
    funcs={s['name']:s for s in symbols if s['type']==2 and s['section']==sec['index']}
    ops={name:[(at,n,word) for at,(n,word) in ins.items() if includes(f,at,n)]
         for name,f in funcs.items()}
    return code,ops,funcs,sections,symbols,relocs


def scan(code,ops,name):
    insn,=[i for i,s in enumerate(ops[name]) if s[2].startswith(('bsf ','tzcnt '))]
    at,n,word=ops[name][insn]
    assert word=='bsf eax,eax' and code[at:at+n]==b'\x0f\xbc\xc0'
    return insn


source_root=here.parents[2]
tree=(source_root/'test/ricetree/tree.h').read_bytes()
word=(source_root/'toolchain/word.h').read_bytes()
assert sha(tree)=='b3c7bdc2787b45d0539ae88e892c046950c0fd72122166bbadf7d65b96b29011'
assert sha(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
u32,u64=word[476:502],word[431:458]
slot=tree[4352:4476]
assert sha(slot)=='6a1b29a1428744e2c8f4686fa1ac60ac16638bdd27fe0aec161d61c5ec0faf0d'
decls=u32+u64
head=decls+slot
wrapper=b'u32 slot_entry(u64 h, u32 slots) { return tree_slot(h, slots); }\n'
authentic=head+wrapper
assert len(authentic)==242 and sha(authentic)=='c385f0f0cdbd267b52bcb88d7af8593880e8a4256146c6302032ed1c9d4a42be'
hist=out/'historical'
write(hist,{'unit.c':authentic})
err=run([old,'-MMD','-c','unit.c'],hist,status=1,settings=strict)
assert not err.stdout and err.stderr==b'unit.c:3:99: error: unknown function\n'
assert not list(hist.glob('unit.[od]'))
offset=authentic.index(b'__builtin_ctz')
good=admit('tree-slot',authentic,locations=[(offset,dict(file='unit.c',line=3,column=99))],
           gcc_opts=('-O0','-O2'))
code,ops,funcs,sections,syms,rels=text(good/'unit.o')
assert next(s for s in sections if s['name']=='.symtab')['info']==3
assert [(s['name'],s['bind']) for s in syms[2:]]==[('tree_slot',0),('slot_entry',1)]
assert list(funcs)==['tree_slot','slot_entry'] and not rels
i=scan(code,ops,'tree_slot')
assert ops['tree_slot'][i-1][2].startswith('mov eax,DWORD PTR [rbp')
assert [x for _,_,x in ops['tree_slot'] if x.startswith(('imul ','sub ecx','shr '))]==[
    'imul rax,rcx','sub ecx,eax','shr rax,cl']
call,=[at for at,n,_ in ops['slot_entry'] if n==5 and code[at]==0xe8]
disp,=struct.unpack_from('<i',code,call+1)
target_at=funcs['tree_slot']['value']
assert call+5+disp==target_at
tree_scan=ops['tree_slot'][i][0]
src=b'#include "slot.h"\n'+wrapper
edit=head.replace(b'0x9e3779b97f4a7c15ull',b'0x9e3779b97f4a7c17ull')
assert edit!=head and len(edit)==len(head)
b0=admit('header',src,{'slot.h':head})
b1=admit('edited',src,{'slot.h':edit},gcc_opts=('-O0','-O2'))
stock_o=(good/'unit.o').read_bytes()
edit_o=(b1/'unit.o').read_bytes()
assert stock_o==(b0/'unit.o').read_bytes()!=edit_o


def slot_oracle(h, exponent, factor):
    return (h*factor % 2**64) // 2**(64-exponent)


rng=random.Random(0x2aa1fc61)
basis=[(1<<i,k) for k in range(1,32) for i in range(64)]
edges=[(h,k) for k in range(1,32) for h in (0,2**64-1,0x5555555555555555,0xaaaaaaaaaaaaaaaa)]
mixed=[(rng.getrandbits(64),rng.randrange(1,32)) for _ in range(513)]
assert len(set(basis+edges+mixed))==len(basis+edges+mixed)
rows=[]
for h,k in basis+edges+mixed:
    c0,c1=(slot_oracle(h,k,factor) for factor in (0x9e3779b97f4a7c15,0x9e3779b97f4a7c17))
    assert 0<=c0<1<<k and 0<=c1<1<<k
    rows.append(f'{{{h}ULL,{1<<k}u,{c0}u,{c1}u}},\n')
driver=decls+('''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"LP64");
u32 slot_entry(u64,u32);
static const struct Row {u64 h; u32 slots,base,edit;} samples[]={
'''+''.join(rows)+'''};
int main(int argc,char**argv){
    (void)argv;
    for(unsigned i=0;i<sizeof(samples)/sizeof(samples[0]);++i){
        const struct Row r=samples[i];
        const u32 answer=slot_entry(r.h,r.slots);
        if(answer>=r.slots||answer!=(argc>1?r.edit:r.base))return 1;
    }
    return 0;
}
''').encode()
write(out,{'tree-driver.c':driver})
run([*ref,'-O2','-c','tree-driver.c'])
link(good,'tree-driver',reference=(0,2))
link(b1,'tree-driver',['edited'],reference=(0,2))
link(b1,'tree-driver',expected=1,reference=(0,2))

with tempfile.TemporaryDirectory(prefix='cozaic-ctz-make-') as temp:
    d=Path(temp)
    write(d,{'unit.c':src,'slot.h':head,'driver.c':driver,
             'independent.c':b'int independent(void){return 79;}\n'})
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
    for f in d.iterdir():os.utime(f,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),
         'LINKER='+ld,'GCC='+' '.join(map(str,[*ref,'-O2']))]
    run(cmd,d);run(['./app'],d);run([*cmd,'-q'],d)
    assert (d/'unit.o').read_bytes()==stock_o
    outputs=('app','unit.o','independent.o','driver.o')
    for i,data,obj,args in ((1,edit,edit_o,['edited']),(3,head,stock_o,[])):
        epoch=1700000000+i
        for f in outputs:os.utime(d/f,(epoch,epoch))
        (d/'slot.h').write_bytes(data);os.utime(d/'slot.h',(epoch+1,epoch+1))
        run([*cmd,'-q'],d,status=1);run(cmd,d);run(['./app',*args],d);run([*cmd,'-q'],d)
        assert {f for f in outputs if (d/f).stat().st_mtime_ns!=epoch*10**9}=={'unit.o','app'}
        assert (d/'unit.o').read_bytes()==obj and (d/'unit.d').read_bytes()==b'unit.o: unit.c slot.h\n'

# Values stay in the defined domain after conversion to unsigned word.
# For all such values high qword bits are irrelevant; opcode and fused
# low-slot load, not undefined ctz(1ULL<<32), certify operand width.
types=['int','unsigned int','long','unsigned long','long long','unsigned long long']
protos=[f'int bits_{i}({t} x)' for i,t in enumerate(types)]
matrix_source=''.join(s+'{return __builtin_ctz(x);}\n' for s in protos).encode()
matrix=admit('ctz-matrix',matrix_source,gcc_opts=('-O0','-O2'))
code,ops,funcs,_,_,rels=text(matrix/'unit.o')
assert not rels and len(funcs)==6
for f in funcs:
    i=scan(code,ops,f)
    at,n,load=ops[f][i-1]
    assert load.startswith('mov eax,DWORD PTR [rbp') and code[at:at+2]==b'\x8b\x85'
    assert ops[f][i+1][2]=='leave'
rank_values=[
    [-1,-8,-2**31,1,4,2147483644],
    [1,2,3,0x80000000,0xffffffff,0xfffffffc],
    [-0x100000008,-8,0x100000008,0x80000000,0x600000008],
    [0x100000008,0x123400000008,0x80000000,0xffffffff,0xffffffffffffffff],
    [-0x100000008,-1,0x500000008,0x80000000,0x7000000000000020],
    [0x100000008,0x9000000000000080,0x80000000,0xffffffff,0xffffffffffffffff],
]


def trailing(v):
    x=v%2**32
    assert x
    return next(i for i in range(32) if x>>i&1)


rank_checks=[]
for i,values in enumerate(rank_values):
    cases=values+([1<<j for j in range(32)] if i==1 else [])
    for v in cases:
        literal=str(v)+'LL' if i%2==0 else hex(v)+'ULL'
        rank_checks.append(f'if(bits_{i}({literal})!={trailing(v)})return 2;')
samples=[rng.getrandbits(32) or 1 for _ in range(127)]
for v in samples:
    rank_checks.append(f'if(bits_1({v}u)!={trailing(v)})return 3;')
write(out,{'matrix-driver.c':(''.join(s+';\n' for s in protos)+
           'int main(void){\n'+'\n'.join(rank_checks)+'\nreturn 0;}\n').encode()})
run([*ref,'-O2','-c','matrix-driver.c'])
link(matrix,'matrix-driver',reference=(0,2))

contexts=decls+b'''
u64 peer(u64);
int signed_order(u32 x){return __builtin_ctz(x)<-1;}
u32 view(u32 x){return (u32)__builtin_ctz(x);}
long extend(u32 x){return (long)__builtin_ctz(x);}
int low_call(u64 x){return __builtin_ctz(peer(x));}
int guarded(u64 x,int on){return on && __builtin_ctz(peer(x));}
int post_operand(u32 x){int v=__builtin_ctz(x++);return v+(x-2u);}
struct __builtin_ctz{int a,b;};
int separate_tag(u32 x){return __builtin_ctz(x);}
'''
ctx=admit('contexts',contexts,gcc_opts=('-O0','-O2'))
code,ops,funcs,_,syms,rels=text(ctx/'unit.o')
for f in funcs:scan(code,ops,f)
assert any(w=='setl al' for _,_,w in ops['signed_order'])
for f in ('view','low_call','guarded'):
    assert not any(w=='mov eax,eax' for _,_,w in ops[f])
sites={}
for off,r,addend in rels:
    name,=[name for name,f in funcs.items() if includes(f,off,4)]
    assert r & 0xffffffff==4 and addend==-4 and code[off-1]==0xe8
    sites.setdefault(name,[]).append(syms[r>>32]['name'])
assert sites=={'low_call':['peer'],'guarded':['peer']}
ctx_driver=decls+b'''
int signed_order(u32),low_call(u64),guarded(u64,int),post_operand(u32),separate_tag(u32);
u32 view(u32);
long extend(u32);
static int calls;
static u64 last;
u64 peer(u64 x){++calls;last=x;return x;}
int main(void){
    if(signed_order(0x40000000u)||view(8u)!=3||extend(0x80000000u)!=31||separate_tag(32u)!=5)return 1;
    if(low_call(0x2233445500000008UL)!=3||calls!=1||last!=0x2233445500000008UL)return 2;
    if(guarded(0x100000000UL,0)||calls!=1)return 3;
    if(!guarded(0x100000002UL,1)||calls!=2)return 4;
    if(guarded(0x100000001UL,1)||calls!=3)return 5;
    if(post_operand(2u)!=2||post_operand(8u)!=10)return 6;
    return 0;
}
'''
write(out,{'context-driver.c':ctx_driver})
run([*ref,'-O2','-c','context-driver.c'])
link(ctx,'context-driver',reference=(0,2))

# Reserved spellings remain ordinary when already bound. Compare
# byte-for-byte with the exact Cozaic predecessor, not GCC's
# optimization-dependent semantics for a hand-authored reserved name.
old_cases={
 'old-extern': 'extern int __builtin_ctz(unsigned int); int host(unsigned int x){return __builtin_ctz(x);}',
 'old-definition': 'int __builtin_ctz(unsigned int x){return x+11u;} int host(unsigned int x){return __builtin_ctz(x);}',
 'old-static': 'static inline int __builtin_ctz(unsigned int x){return x+13u;} int host(unsigned int x){return __builtin_ctz(x);}',
 'old-data': 'int __builtin_ctz=2; int host(void){return __builtin_ctz;}',
 'old-typedef': 'typedef int __builtin_ctz; int host(void){__builtin_ctz x=4;return x;}',
 'old-enum': 'enum {__builtin_ctz=2}; int host(void){return __builtin_ctz;}',
 'old-similar': 'int __builtin_ctza(unsigned int x){return x+3u;} int host(unsigned int x){return __builtin_ctza(x);}',
 'old-macro': '#define __builtin_ctz(x) ((x)+7)\nint host(unsigned int x){return __builtin_ctz(x);}',
}
for name,s in old_cases.items():
    d=admit(name,(s+'\n').encode(),ordinary=True,gcc_opts=())
    code,ops,fs,_,sym,rel=text(d/'unit.o')
    assert all(not word.startswith(('bsf ','tzcnt ')) for ins in ops.values() for _,_,word in ins)
    if name=='old-extern':
        (off,r,addend),=rel
        assert addend==-4 and r&0xffffffff==4 and code[off-1]==0xe8
        assert sym[r>>32]['name']=='__builtin_ctz' and sym[r>>32]['section']==0
for name,answer in [('old-definition',15),('old-static',17),('old-macro',11),('old-similar',7)]:
    driver=name+'-driver'
    write(out,{driver+'.c':f'int host(unsigned int);int main(void){{return host(4)!={answer};}}\n'.encode()})
    run([*ref,'-O2','-c',driver+'.c'])
    link(out/name,driver,reference=())

# Retain the existing costs/caps, not a new stack or AST policy.
paren='('*46
closing=')'*46
nest=admit('nest-fit',f'int f(unsigned int x){{return {paren}__builtin_ctz(x){closing};}}\n'.encode())
write(out,{'nest-driver.c':b'int f(unsigned int);int main(void){return f(8u)!=3;}\n'})
run([*ref,'-O2','-c','nest-driver.c']);link(nest,'nest-driver')


def balanced(n,leftmost):
    if n==1:return leftmost
    half=n//2
    return '('+balanced(half,leftmost)+'+'+balanced(n-half,'__builtin_ctz(x)')+')'


fit=balanced(2730,'~~__builtin_ctz(x)')
arena=admit('ast-fit',f'int f(unsigned int x){{return {fit};}}\n'.encode())
write(out,{'arena-driver.c':b'int f(unsigned int);int main(void){return f(8u)!=8190;}\n'})
run([*ref,'-O2','-c','arena-driver.c']);link(arena,'arena-driver')

arity='__builtin_ctz requires exactly one argument'
type_error='__builtin_ctz requires an integer argument'
unchanged=[
 ('local','int f(int __builtin_ctz){return @__builtin_ctz(1);}','a local scalar cannot be called'),
 ('later-fn','int f(unsigned int x){return @__builtin_ctz(x);} static inline int __builtin_ctz(unsigned int x){return x+11u;}',
  'static inline function is not yet visible'),
 ('data','int __builtin_ctz=2; int f(void){return @__builtin_ctz(1u);}','unknown function'),
 ('typedef','typedef int __builtin_ctz; int f(void){return @__builtin_ctz(1u);}','unknown function'),
 ('enum','enum {__builtin_ctz=2}; int f(void){return @__builtin_ctz(1u);}','unknown function'),
 ('bare','int f(void){return @__builtin_ctz;}','unknown variable'),
 ('ctzl','int f(void){return @__builtin_ctzl(8UL);}','unknown function'),
 ('unrelated','int f(void){return @other(8u);}','unknown function'),
]
word_name='__builtin_ctz'
for i in range(len(word_name)):
    different=word_name[:i]+'Z'+word_name[i+1:]
    unchanged.append((f'spelling-{i}',f'int f(void){{return @{different}(8u);}}','unknown function'))
changes=[
 ('empty','int f(void){return @__builtin_ctz();}',arity,1),
 ('two','int f(void){return @__builtin_ctz(2u,4u);}',arity,1),
 ('trailing-comma','int f(void){return @__builtin_ctz(2u,);}',arity,1),
 ('child-priority','int f(void){return __builtin_ctz(@unknown,4u);}','unknown variable',1),
 ('missing-close','int f(unsigned int x){return __builtin_ctz(x@;}','expected ) after builtin argument',1),
 ('void','void v(void);int f(void){return @__builtin_ctz(v());}',type_error,1),
 ('pair','struct P {int a,b;};struct P p(void);int f(void){return @__builtin_ctz(p());}',type_error,1),
 ('post-result','int f(unsigned int x){return __builtin_ctz(x)@++;}','increment needs a writable scalar lvalue',1),
 ('prefix-result','int f(unsigned int x){return ++__builtin_ctz(x)@;}','increment needs a writable scalar lvalue',1),
 ('assign-result','int f(unsigned int x){__builtin_ctz(x)=1@;return 0;}','assignment needs a writable lvalue',1),
 ('member-result','int f(unsigned int x){return __builtin_ctz(x).@a;}','member access requires a pair',1),
 ('depth',f'int f(unsigned int x){{return ({paren}__builtin_ctz(@x){closing});}}',
  'expression nesting too deep',0),
 ('capacity',f'int f(unsigned int x){{return ~{fit}@;}}','expression too complex',0),
]
for name,marked,reason,gcc_status in [*(x+(None,) for x in unchanged),*changes]:
    index=marked.index('@')+1
    files={'unit.c':b'#include "bad.h"\r\n',
           'bad.h':b'// locale\r\n'+marked.replace('@','').encode()+b'\r\n'}
    d=out/name
    dep=(b0/'unit.d').read_bytes()
    write(d,{**files,'unit.o':stock_o,'unit.d':dep})
    want=f'bad.h:2:{index}: error: {reason}\n'.encode()
    r=run([cli,'-MMD','-c','unit.c'],d,status=1,settings=strict)
    assert r.stderr==want and not r.stdout,(name,r.stderr,want)
    if gcc_status is None:
        r=run([old,'-MMD','-c','unit.c'],d,status=1,settings=strict)
        assert r.stderr==want and not r.stdout,(name,r.stderr,want)
    else:
        run([*ref,'-fsyntax-only','unit.c'],d,status=gcc_status)
    assert (d/'unit.o').read_bytes()==stock_o and (d/'unit.d').read_bytes()==dep
    assert not list(d.glob('.cozaic-*.tmp'))
    manifest.append(dict(name=name,inputs=list(files),phase='object',
                         error=dict(file='bad.h',line=2,column=index,reason=reason)))

# Keep the earlier exact rejection and held result, then test these
# same CRLF bytes as an admitted CTZ64 leaf.
ctz64_source=b'int f(void){return __builtin_ctzll(8ULL);}'
ctz64_root=b'#include "bad.h"\r\n'
ctz64_header=b'// locale\r\n'+ctz64_source+b'\r\n'
past=out/'ctzll/pre-admission'
write(past,{'unit.c':ctz64_root,'bad.h':ctz64_header,'unit.o':stock_o,'unit.d':(b0/'unit.d').read_bytes()})
r=run([old,'-MMD','-c','unit.c'],past,status=1,settings=strict)
assert not r.stdout and r.stderr==b'bad.h:2:20: error: unknown function\n'
assert (past/'unit.o').read_bytes()==stock_o and (past/'unit.d').read_bytes()==(b0/'unit.d').read_bytes()
assert not list(past.glob('.cozaic-*.tmp'))
write(past,{'old.err':r.stderr})
d=admit('ctzll',ctz64_root,{'bad.h':ctz64_header},gcc_opts=('-O0','-O2'))
write(out,{'ctz64-driver.c':b'int f(void);int main(void){return f()!=3;}\n'})
run([*ref,'-O2','-c','ctz64-driver.c'])
link(d,'ctz64-driver',reference=(0,2))

result=dict(fixtures=len(manifest),rejected=len(unchanged)+len(changes),
            exactPriorRefusals=len(unchanged),ordinaryELFParity=len(old_cases),
            originalSource=sha(authentic),treeELF=sha(stock_o),editedELF=sha(edit_o),
            treeSlots=31,hashBasis=len(basis),treeEdges=len(edges),mixed=len(mixed),
            slotCases=len(rows),directCall=dict(offset=call,disp=disp,callee=target_at),
            scanOffset=tree_scan,intrinsicTypes=6,intrinsicCases=len(rank_checks),
            nestCapacity=46,astCapacity=8191,gcc=version,make='4.4.1')
(out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
(out/'links.json').write_text(json.dumps(links,indent=2)+'\n')
(out/'native.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps(result))
