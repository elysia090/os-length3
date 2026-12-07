#!/usr/bin/env python3
"""Pinned dynamic addition/subtraction across all four scalar types."""
import argparse
import hashlib
import itertools
import json
import operator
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
source='lp64_addsub.c'
header='local/lp64_transport.h'
original=(here.parent/'fixtures/source'/header).read_bytes()
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert b'~(((x & low7) + low7) | x | low7)' in word and b'i > 8 ? i - 8 : 0' in word
ops={'add':('+',operator.add), 'sub':('-',operator.sub)}
pairs=list(itertools.product(types,repeat=2))

def binary(l,r,op):
    return f'u64 lp_ar_{op}_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def matrix(keys):
    return ''.join(binary(l,r,op)+f'{{return x {spelling} y;}}\n'
                   for l,r in itertools.product(keys,repeat=2)
                   for op,(spelling,_) in ops.items())

carry='u64 lp_ar_carry(u64 x,u64 y){return x+y;}'
borrow='u64 lp_ar_borrow(u64 x,u64 y){return x-y;}'
rank='int lp_ar_rank(i64 x,unsigned int y){return (x+y)<0;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
{carry}
{borrow}
{rank}
int lp_ar_unsigned(i64 x,u64 y) {{return (x+y)<0;}}
u64 lp_ar_zeros(u64 x,u64 low7) {{return ~(((x & low7) + low7) | x | low7);}}
i64 lp_ar_window(i64 i) {{if(i>8)return i-8;return 0;}}
u64 lp_ar_stamp(u64 x) {{return x+LP_STAMP;}}
extern u64 lp_ar_left(int);
extern u64 lp_ar_right(int);
u64 lp_ar_nested(int a,int b,u64 c) {{return lp_ar_left(a) - (lp_ar_right(b)+c);}}
'''
driver=f'#include "{header}"\n'
driver+=''.join(binary(l,r,op)+';\n' for l,r in pairs for op in ops)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
u64 lp_ar_carry(u64,u64),lp_ar_borrow(u64,u64),lp_ar_zeros(u64,u64);
int lp_ar_rank(i64,unsigned int),lp_ar_unsigned(i64,u64);
i64 lp_ar_window(i64);
u64 lp_ar_stamp(u64),lp_ar_nested(int,int,u64);
static int left,right;
u64 lp_ar_left(int x){++left;return (u64)(unsigned int)x<<32;}
u64 lp_ar_right(int y){++right;return (u64)(unsigned int)y<<32;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_ar_carry(0xffffffffUL,1)!=0x100000000UL||
       lp_ar_carry(0xffffffffffffffffUL,1)!=0)return 81;
    if(lp_ar_borrow(0x100000000UL,1)!=0xffffffffUL||
       lp_ar_borrow(0,1)!=0xffffffffffffffffUL)return 82;
    if(lp_ar_rank(-0x100000000L,1)!=1||lp_ar_unsigned(-0x100000000L,1)!=0)return 83;
    if(lp_ar_nested(4,1,0x100000001UL)!=0x1ffffffffUL||left!=1||right!=1)return 84;
    if(lp_ar_stamp(0xffffffffUL)!=(argc==2?0x10000000dUL:0x10000000cUL))return 85;
    if(lp_ar_window(0)!=0||lp_ar_window(8)!=0||lp_ar_window(9)!=1||
       lp_ar_window(0x100000000L)!=0xfffffff8L)return 86;
    struct Pair { unsigned int i,j; u64 want; };
'''
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'
driver+='''
for(unsigned int j=0;j<sizeof(a_w)/sizeof(*a_w);++j){
    const u64 low7=0x7f7f7f7f7f7f7f7fUL,x=a_w[j];
    if(lp_ar_zeros(x,low7)!=~(((x & low7) + low7) | x | low7))return 87;
}
'''
observations=excluded=0
for l,r in pairs:
    xs,ys=types[l][3],types[r][3]
    width,signed=model(l,r)
    for op,(_,f) in ops.items():
        tag=op+'_'+l+r
        valid=[]
        for (i,x),(j,y) in itertools.product(enumerate(xs),enumerate(ys)):
            mathematical=f(x,y)
            if signed and not -2**(width-1)<=mathematical<2**(width-1):
                excluded+=1
                continue  # no signed-overflow call, even on GCC
            v=mathematical if signed else mathematical%2**width
            valid.append(f'{{{i}u,{j}u,{ctype("w",v%2**64)}}}')
        observations+=len(valid)
        driver+='const struct Pair want_'+tag+'[]={'+','.join(valid)+'};\n'
        driver+=f'''for(unsigned int i=0;i<{len(valid)};++i){{
            const struct Pair p=want_{tag}[i];
            if(lp_ar_{tag}(a_{l}[p.i],a_{r}[p.j])!=p.want)return 88;
        }}\n'''
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def lines(name):
        return [(at,op) for at,(size,op) in decoded.items() if includes(funcs[name],at,size)]
    shapes={32:0,64:0}
    for l,r in pairs:
        width,_=model(l,r)
        for op in ops:
            ins=lines(f'lp_ar_{op}_{l}{r}')
            expected=(('add rax,rcx' if width==64 else 'add eax,ecx') if op=='add' else
                      ('sub QWORD PTR [rsp],rax' if width==64 else 'sub ecx,eax'))
            match=[at for at,word in ins if word==expected]
            assert len(match)==1,(l,r,op,ins)
            if width==64 and op=='sub':
                assert code[match[0]:match[0]+5]==b'\x48\x29\x04\x24\x58',ins
            shapes[width]+=1
    assert any(op=='setl al' for _,op in lines('lp_ar_rank'))
    assert any(op=='setb al' for _,op in lines('lp_ar_unsigned'))
    expected={'lp_ar_left','lp_ar_right'}
    assert len(relocs)==2 and {symbols[info>>32]['name'] for _,info,_ in relocs}==expected
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 for off,info,addend in relocs)
    return shapes

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-addsub-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_addsub.o driver.o
	$(LINKER) -o $@ $^
lp64_addsub.o: lp64_addsub.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_addsub.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'64-bit integer operation outside scalar transport' in bad.stderr,bad.stderr
        (w/'dwords.c').write_text(f'#include "{header}"\n'+matrix('iu'))
        run([base,'-c','dwords.c','-o','baseline.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'baseline.o').read_bytes()
    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_addsub.o: lp64_addsub.c local/lp64_transport.h\n'
    assert (w/'lp64_addsub.d').read_bytes()==dep
    shape=audit(w/'lp64_addsub.o')
    assert shape=={32:8,64:24}
    for name in (source,'driver.o','lp64_addsub.o'):shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT','lp64_addsub.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('carry',carry,'u64 lp_ar_carry(u64 x,u64 y){unsigned int a=x,b=y;return a+b;}',81),
        ('order',borrow,'u64 lp_ar_borrow(u64 x,u64 y){return y-x;}',82),
        ('rank',rank,'int lp_ar_rank(i64 x,unsigned int y){u64 v=y;return (x+v)<0;}',83),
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
    for name in ('app','lp64_addsub.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app','lp64_addsub.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_addsub.o'}
    assert (w/'lp64_addsub.d').read_bytes()==dep
    assert (w/'lp64_addsub.o').read_bytes()!=(out/'lp64_addsub.o').read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/'lp64_addsub.o',out/'edited.o')
    (out/'original.h').write_bytes(original)

    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    refused=[]
    for source_text,msg,gcc_status in (
        ('long f(long x){return --x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x-=1;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x/=7;return x;}', 'outside scalar transport',0),
        ('void v(void);int f(void){return v()+1;}', 'expected an integer value',1),
    ):
        (w/'boundary.c').write_text(source_text+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([source_text+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,typePairs=len(pairs),definedEvaluations=observations,
            signedOverflowsNotExecuted=excluded,opWidths=shape,validMutations=controls,refused=refused,
            baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/'lp64_addsub.o').read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
