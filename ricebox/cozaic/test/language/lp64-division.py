#!/usr/bin/env python3
"""Defined integer quotient/remainder and extracted Ricebox arithmetic."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes
from lp64 import ctype, model, types

p=argparse.ArgumentParser(description=__doc__)
for name in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=name!='baseline')
a=p.parse_args()
cozaic,root,out=map(Path.resolve,(a.compiler,a.reference_root,a.results))
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}

def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=30)
    assert r.returncode==expected,(argv,r.returncode,r.stdout,r.stderr)
    return r

gcc=root/'usr/bin/gcc'
make=root/'usr/bin/make'
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-O2']
host=env.get('CC_LINKER','cc')
stem='lp64_division'
source=stem+'.c'
header='local/lp64_transport.h'
original=(here.parent/'fixtures/source'/header).read_bytes()
ricebox=here.parents[2]
ratio='rank * keep / total'
turn='i % n'
zoxide=(ricebox/'you/src/zoxide.c').read_text()
wide=(ricebox/'you/src/rg/wide.h').read_text()
assert ('if (total > MAXAGE) rank = '+ratio+';') in zoxide
assert ('at = (u32)('+turn+');') in wide
assert '#define ONE 256u ' in zoxide and '#define MAXAGE (10000u * ONE)' in zoxide
assert 'u64 keep = (u64)MAXAGE * 9 / 10;' in zoxide
assert 'enum { TURNS = 1u << 22 };' in wide
pairs=list(itertools.product(types,repeat=2))
ops={'q':'/','r':'%'}

def binary(l,r,op):
    return f'u64 lp_div_{op}_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def matrix(keys):
    return ''.join(binary(l,r,op)+f'{{return x {spelling} y;}}\n'
                   for l,r in itertools.product(keys,repeat=2) for op,spelling in ops.items())

dividend='u64 lp_div_dividend(u64 x,u64 y){return x/y;}'
divisor='u64 lp_div_divisor(u64 x,u64 y){return x%y;}'
widen='u64 lp_div_widen(int x,u64 y){return x/y;}'
rank='int lp_div_rank(i64 x,unsigned int y){return (x/y)<0;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
{dividend}
{divisor}
{widen}
{rank}
u64 lp_div_stamp(u64 x) {{return x/LP_STAMP;}}
extern u64 lp_div_left(int);
extern u64 lp_div_right(int);
u64 lp_div_once(int a,int b) {{
    u64 result=0;
    result=lp_div_left(a)%lp_div_right(b);
    return result;
}}
u64 lp_div_age(u64 rank,u64 keep,u64 total) {{return {ratio};}}
unsigned int lp_div_turn(u64 i,unsigned int n) {{return {turn};}}
'''
driver=f'#include "{header}"\n'
driver+=''.join(binary(l,r,op)+';\n' for l,r in pairs for op in ops)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
u64 lp_div_dividend(u64,u64),lp_div_divisor(u64,u64),lp_div_widen(int,u64);
int lp_div_rank(i64,unsigned int);
u64 lp_div_stamp(u64),lp_div_once(int,int),lp_div_age(u64,u64,u64);
unsigned int lp_div_turn(u64,unsigned int);
static int left,right;
u64 lp_div_left(int x){++left;return ((u64)(unsigned int)x<<32)|5;}
u64 lp_div_right(int y){++right;return ((u64)(unsigned int)y<<32)|1;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_div_dividend((3UL<<32)+7,3)!=(1UL<<32)+2)return 112;
    if(lp_div_divisor((2UL<<32)+5,(1UL<<32)+1)!=3)return 113;
    if(lp_div_widen(-1,2)!=0x7fffffffffffffffUL)return 114;
    if(lp_div_rank(-7,3)!=1)return 115;
    if(lp_div_q_ll(-7,3)!=(u64)-2||lp_div_r_ll(-7,3)!=(u64)-1||
       lp_div_q_ll(7,-3)!=(u64)-2||lp_div_r_ll(7,-3)!=1)return 116;
    if(lp_div_once(2,1)!=3||left!=1||right!=1)return 117;
    if(lp_div_stamp(1UL<<46)!=(1UL<<46)/(argc==2?14UL:13UL))return 118;
'''
ages=[(256,2560001), (2**32+7,2**33+3), (2**40,2**41+9), (34,2**40), (2**32-1,2**32-1)]
keep=256*10000*9//10
for n,total in ages:
    assert 0<=n<=2**40 and total>=n and total>256*10000 and n*keep<2**64
    driver+=f'if(lp_div_age({n}UL,{keep}UL,{total}UL)!={n*keep//total}UL)return 119;\n'
turns=list(itertools.product((2**22,2**32+5,2**63+11,2**64-1),(1,2,3,7,64)))
for i,n in turns:
    driver+=f'if(lp_div_turn({i}UL,{n}u)!={i%n}u)return 120;\n'
driver+='struct Pair { unsigned int a,b; u64 q,r; };\n'
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'

observations=zero=overflow=0
for l,r in pairs:
    width,signed=model(l,r)
    valid=[]
    for (i,x),(j,y) in itertools.product(enumerate(types[l][3]),enumerate(types[r][3])):
        if not signed:
            x,y=x%2**width,y%2**width
        if y==0:
            zero+=1
            continue
        if signed and x==-2**(width-1) and y==-1:
            overflow+=1
            continue
        q=abs(x)//abs(y)
        if (x<0)!=(y<0):q=-q
        rem=x-q*y
        assert abs(rem)<abs(y) and (not rem or (rem<0)==(x<0))
        valid.append(f'{{{i}u,{j}u,{ctype("w",q%2**64)},{ctype("w",rem%2**64)}}}')
    observations+=2*len(valid)
    tag=l+r
    driver+=f'const struct Pair want_{tag}[]={{'+','.join(valid)+'};\n'
    driver+=f'''for(unsigned int i=0;i<{len(valid)};++i){{
        const struct Pair p=want_{tag}[i];
        if(lp_div_q_{tag}(a_{l}[p.a],a_{r}[p.b])!=p.q||
           lp_div_r_{tag}(a_{l}[p.a],a_{r}[p.b])!=p.r)return 121;
    }}\n'''
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def lines(name):
        return [(at,word) for at,(size,word) in decoded.items() if includes(funcs[name],at,size)]
    def divide(name,width,signed,op):
        ins=lines(name)
        mnemonic=('idiv' if signed else 'div')+(' rcx' if width==64 else ' r8d')
        match=[at for at,word in ins if word.startswith(('idiv ','div '))]
        assert len(match)==1 and decoded[match[0]][1]==mnemonic,(name,ins)
        at=match[0]
        prep=b'\x48\x91' if width==64 else b'\x41\x89\xc0\x89\xc8'
        prep+=(b'\x48\x99' if width==64 else b'\x99') if signed else b'\x31\xd2'
        opbytes=bytes((0x48 if width==64 else 0x41,0xf7,(0xf8 if signed else 0xf0)+(width==64)))
        assert code[at-len(prep):at+len(opbytes)]==prep+opbytes,(name,ins)
        if op=='r':
            mv=b'\x48\x89\xd0' if width==64 else b'\x89\xd0'
            assert code[at+len(opbytes):at+len(opbytes)+len(mv)]==mv,(name,ins)
    shapes={32:0,64:0}
    for l,r in pairs:
        width,signed=model(l,r)
        for op in ops:
            divide(f'lp_div_{op}_{l}{r}',width,signed,op)
            shapes[width]+=1
    divide('lp_div_age',64,False,'q')
    assert any(word=='imul rax,rcx' for _,word in lines('lp_div_age'))
    divide('lp_div_turn',64,False,'r')
    divide('lp_div_once',64,False,'r')
    assert any(word=='setl al' for _,word in lines('lp_div_rank'))
    assert sorted(symbols[info>>32]['name'] for _,info,_ in relocs)==['lp_div_left','lp_div_right']
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 and
               includes(funcs['lp_div_once'],off,4) for off,info,addend in relocs)
    return shapes

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-division-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_division.o driver.o
	$(LINKER) -o $@ $^
lp64_division.o: lp64_division.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_division.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'64-bit integer operation outside scalar transport' in bad.stderr,bad.stderr
        (w/'dwords.c').write_text(f'#include "{header}"\n'+matrix('iu')+'''
int lp_div_dword_assign(int x,int y){x/=y;return x;}
unsigned lp_rem_dword_assign(unsigned x,unsigned y){x%=y;return x;}
''')
        run([base,'-c','dwords.c','-o','baseline.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'baseline.o').read_bytes()
    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_division.o: lp64_division.c local/lp64_transport.h\n'
    assert (w/(stem+'.d')).read_bytes()==dep
    shape=audit(w/(stem+'.o'))
    assert shape=={32:8,64:24}
    for name in (source,'driver.o',stem+'.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT',stem+'.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('dividend',dividend,'u64 lp_div_dividend(u64 x,u64 y){unsigned int a=x;return a/y;}',112),
        ('divisor',divisor,'u64 lp_div_divisor(u64 x,u64 y){unsigned int a=y;return x%a;}',113),
        ('extend',widen,'u64 lp_div_widen(int x,u64 y){unsigned int a=x;return a/y;}',114),
        ('rank',rank,'int lp_div_rank(i64 x,unsigned int y){u64 a=y;return (x/a)<0;}',115),
    ):
        assert fixture.count(from_)==1
        c=name+'.c'
        (w/c).write_text(fixture.replace(from_,to))
        run([cozaic,'-c',c],w,settings=strict)
        run([*ref,'-c',c,'-o','ref-'+name+'.o'],w)
        for refname in (name,'ref-'+name):
            run([host,'driver.o',refname+'.o','-o',refname],w)
            run(['./'+refname],w,expected=expected)
        for ext in ('.c','.o'):shutil.copyfile(w/(name+ext),out/(name+ext))
        controls[name]=expected
    for name in ('app',stem+'.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app',stem+'.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app',stem+'.o'}
    assert (w/(stem+'.d')).read_bytes()==dep
    assert (w/(stem+'.o')).read_bytes()!=(out/(stem+'.o')).read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/(stem+'.o'),out/'edited.o')
    (out/'original.h').write_bytes(original)

    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    refused=[]
    for snippet,msg,gcc_status in (
        ('long f(long x){x/=2;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x%=3;return x;}', 'outside scalar transport',0),
        ('long f(long x){return x/4294967296LL;}', 'integer literal outside',0),
        ('void v(void);int f(void){return 7/v();}', 'expected an integer value',1),
    ):
        (w/'boundary.c').write_text(snippet+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([snippet+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,typePairs=len(pairs),definedEvaluations=observations,
            zeroDivisorPairsNotExecuted=zero,signedOverflowPairsNotExecuted=overflow,
            opWidths=shape,ageCases=len(ages),turnCases=len(turns),validMutations=controls,
            refused=refused,baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/(stem+'.o')).read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
