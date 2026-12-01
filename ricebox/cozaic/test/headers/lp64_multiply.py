#!/usr/bin/env python3
"""Pinned LP64 low products, conversion, and the complete lower8 arithmetic."""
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
from lp64_values import ctype, model, types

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
stem='lp64_multiply'
source=stem+'.c'
header='local/lp64_transport.h'
original=(here/'fixture'/header).read_bytes()
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert b'#define ONES 0x0101010101010101ull\n' in word
entry=b'static inline u64 lower8(u64 x) {\n  const u64 high = 0x8080808080808080ull;\n'
assert word.count(entry)==1
start=word.index(entry)+len(entry)
body=word[start:word.index(b'\n}',start)].decode()
pairs=list(itertools.product(types,repeat=2))

def binary(l,r):
    return f'u64 lp_mul_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def matrix(keys):
    return ''.join(binary(l,r)+'{return x*y;}\n' for l,r in itertools.product(keys,repeat=2))

high_in='u64 lp_mul_high_in(u64 x,u64 y){return x*y;}'
high_out='u64 lp_mul_high_out(u64 x,unsigned int y){return x*y;}'
widen='u64 lp_mul_widen(int x,u64 y){return x*y;}'
rank='int lp_mul_rank(i64 x,unsigned int y){return (x*y)<0;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
{high_in}
{high_out}
{widen}
{rank}
u64 lp_mul_stamp(u64 x) {{return x*LP_STAMP;}}
extern u64 lp_mul_left(int);
extern u64 lp_mul_right(int);
u64 lp_mul_once(int a,int b,u64 z) {{return z+lp_mul_left(a)*lp_mul_right(b);}}
u64 lp_mul_lower8(u64 x,u64 high,u64 ONES) {{
{body}
}}
'''
driver=f'#include "{header}"\n#include "word.h"\n'
driver+=''.join(binary(l,r)+';\n' for l,r in pairs)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
u64 lp_mul_high_in(u64,u64),lp_mul_high_out(u64,unsigned int),lp_mul_widen(int,u64);
int lp_mul_rank(i64,unsigned int);
u64 lp_mul_stamp(u64),lp_mul_once(int,int,u64),lp_mul_lower8(u64,u64,u64);
static int left,right;
u64 lp_mul_left(int x){++left;return (u64)(unsigned int)x<<32;}
u64 lp_mul_right(int y){++right;return (u64)(unsigned int)y+1;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_mul_high_in(1UL<<32,3)!=(3UL<<32))return 102;
    if(lp_mul_high_out(65536,65536)!=(1UL<<32))return 103;
    if(lp_mul_widen(-1,3)!=0xfffffffffffffffdUL)return 104;
    if(lp_mul_rank(-0x100000000L,1)!=1)return 105;
    if(lp_mul_once(2,2,17)!=(6UL<<32)+17||left!=1||right!=1)return 106;
    if(lp_mul_stamp(1UL<<32)!=((argc==2?14UL:13UL)<<32))return 107;
    for(unsigned int i=0;i<256;++i){
        u64 x=0, want=0;
        for(unsigned int lane=0;lane<8;++lane){
            unsigned int value=(i+37*lane)&255u, b=value;
            if(b>='A'&&b<='Z')b+='a'-'A';
            x|=(u64)value<<(8*lane);
            want|=(u64)b<<(8*lane);
        }
        if(lower8(x)!=want||lp_mul_lower8(x,0x8080808080808080UL,ONES)!=want)return 108;
    }
    struct Pair { unsigned int i,j; u64 want; };
'''
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'
observations=excluded=0
for l,r in pairs:
    width,signed=model(l,r)
    valid=[]
    for (i,x),(j,y) in itertools.product(enumerate(types[l][3]),enumerate(types[r][3])):
        value=x*y
        if signed and not -2**(width-1)<=value<2**(width-1):
            excluded+=1
            continue
        if not signed:value%=2**width
        valid.append(f'{{{i}u,{j}u,{ctype("w",value%2**64)}}}')
    observations+=len(valid)
    driver+=f'const struct Pair want_{l}{r}[]={{'+','.join(valid)+'};\n'
    driver+=f'''for(unsigned int i=0;i<{len(valid)};++i){{
        const struct Pair p=want_{l}{r}[i];
        if(lp_mul_{l}{r}(a_{l}[p.i],a_{r}[p.j])!=p.want)return 109;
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
    def multiply(name,width,count):
        instruction='imul rax,rcx' if width==64 else 'imul eax,ecx'
        enc=b'\x48\x0f\xaf\xc1' if width==64 else b'\x0f\xaf\xc1'
        matched=[(at,word) for at,word in lines(name) if word.startswith('imul ')]
        assert len(matched)==count and all(word==instruction and code[at:at+len(enc)]==enc
                                           for at,word in matched),(name,matched)
    shapes={32:0,64:0}
    for l,r in pairs:
        width,_=model(l,r)
        multiply('lp_mul_'+l+r,width,1)
        shapes[width]+=1
    multiply('lp_mul_lower8',64,2)
    assert any(word=='shr rax,0x2' for _,word in lines('lp_mul_lower8'))
    assert any(word=='setl al' for _,word in lines('lp_mul_rank'))
    assert sorted(symbols[info>>32]['name'] for _,info,_ in relocs)==['lp_mul_left','lp_mul_right']
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 and
               includes(funcs['lp_mul_once'],off,4) for off,info,addend in relocs)
    return shapes

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-multiply-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'word.h').write_bytes(word)
    (w/'Makefile').write_text('''app: lp64_multiply.o driver.o
	$(LINKER) -o $@ $^
lp64_multiply.o: lp64_multiply.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c word.h
	$(REFERENCE) -c $< -o $@
-include lp64_multiply.d
''')
    for name in (source,header,'word.h','driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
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
    dep=b'lp64_multiply.o: lp64_multiply.c local/lp64_transport.h\n'
    assert (w/(stem+'.d')).read_bytes()==dep
    shape=audit(w/(stem+'.o'))
    assert shape=={32:4,64:12}
    for name in (source,'driver.o',stem+'.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT',stem+'.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('input',high_in,'u64 lp_mul_high_in(u64 x,u64 y){unsigned int a=x;return a*y;}',102),
        ('product',high_out,'u64 lp_mul_high_out(u64 x,unsigned int y){unsigned int a=x;return a*y;}',103),
        ('extend',widen,'u64 lp_mul_widen(int x,u64 y){unsigned int a=x;return a*y;}',104),
        ('rank',rank,'int lp_mul_rank(i64 x,unsigned int y){u64 a=y;return (x*a)<0;}',105),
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
        ('long f(long x){x/=7;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x%=3;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x*=2;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){return x*4294967296ULL;}', 'integer literal outside',0),
        ('void v(void);int f(void){return v()*1;}', 'expected an integer value',1),
    ):
        (w/'boundary.c').write_text(snippet+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([snippet+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,typePairs=len(pairs),definedEvaluations=observations,
            signedOverflowsNotExecuted=excluded,opWidths=shape,lower8Words=256,
            originalWordHeader=hashlib.sha256(word).hexdigest(),
            validMutations=controls,refused=refused,baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/(stem+'.o')).read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
