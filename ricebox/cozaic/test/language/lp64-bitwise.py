#!/usr/bin/env python3
"""Full-width bitwise values and result types in the four scalar profiles."""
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
source='lp64_bitwise.c'
header='local/lp64_transport.h'
original=(here.parent/'fixtures/source'/header).read_bytes()
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert all(snippet in word for snippet in (b'~(((x & low7) + low7) | x | low7)',
                                          b'x & ~high',b'ld64(a) ^ ld64(b)'))
ops={'and':('&',operator.and_), 'or':('|',operator.or_), 'xor':('^',operator.xor)}
pairs=list(itertools.product(types,repeat=2))

def uint64(bits,width,signed):
    """Interpret the operation's exact typed word, then convert to u64."""
    v=bits%2**width
    if signed and v>=2**(width-1):v-=2**width
    return v%2**64

def binary(l,r,op):
    return f'u64 lp_bw_{op}_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def unary(k):
    return f'u64 lp_bw_not_{k}({types[k][0]} x)'

def matrix(keys):
    return ''.join(binary(l,r,op)+f'{{return x {spelling} y;}}\n'
                   for l,r in itertools.product(keys,repeat=2)
                   for op,(spelling,_) in ops.items())+''.join(
                   unary(k)+'{return ~x;}\n' for k in keys)

rank='int lp_bw_rank(i64 x,unsigned int y){return (x|y)<0;}'
sign='int lp_bw_sign(i64 x,u64 y){return (x|y)<0;}'
high='u64 lp_bw_high(u64 x,u64 y){return x^y;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
{rank}
{sign}
{high}
u64 lp_bw_low7(u64 x,u64 high) {{return x & ~high;}}
u64 lp_bw_zeros_tail(u64 add,u64 x,u64 low7) {{return ~(add | x | low7);}}
u64 lp_bw_stamp(u64 x) {{return x^LP_STAMP;}}
extern u64 lp_bw_left(int);
extern u64 lp_bw_right(int);
u64 lp_bw_once(int a,int b) {{return lp_bw_left(a) ^ lp_bw_right(b);}}
'''
driver=f'#include "{header}"\n'
driver+=''.join(binary(l,r,op)+';\n' for l,r in pairs for op in ops)
driver+=''.join(unary(k)+';\n' for k in types)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
int lp_bw_rank(i64,unsigned int),lp_bw_sign(i64,u64);
u64 lp_bw_high(u64,u64),lp_bw_low7(u64,u64),lp_bw_zeros_tail(u64,u64,u64);
u64 lp_bw_stamp(u64),lp_bw_once(int,int);
static int left,right;
u64 lp_bw_left(int x){++left;return (u64)(unsigned int)x<<32;}
u64 lp_bw_right(int y){++right;return (u64)(unsigned int)y<<33;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_bw_rank(-0x100000000L,1)!=1)return 71;
    if(lp_bw_sign(-0x100000000L,1)!=0)return 72;
    if(lp_bw_high(0,0x100000000UL)!=0x100000000UL)return 73;
    if(lp_bw_once(1,1)!=0x300000000UL||left!=1||right!=1)return 74;
    const u64 digit=0x100000000UL;
    if(lp_bw_stamp(digit)!=(digit^(argc==2?14u:13u)))return 75;
'''
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'
driver+='''
for(unsigned int j=0;j<sizeof(a_w)/sizeof(*a_w);++j){
    const u64 low7=0x7f7f7f7f7f7f7f7fUL, high=0x8080808080808080UL,x=a_w[j];
    u64 add=(x&low7)+low7;
    if(lp_bw_low7(x,high)!=(x&~high)||lp_bw_zeros_tail(add,x,low7)!=~(add|x|low7))return 76;
}
'''
observations=0
for l,r in pairs:
    xs,ys=types[l][3],types[r][3]
    width,signed=model(l,r)
    for op,(_,f) in ops.items():
        tag=op+'_'+l+r
        expect=[uint64(f(x,y),width,signed) for x,y in itertools.product(xs,ys)]
        observations+=len(expect)
        driver+='const u64 want_'+tag+'[]={'+','.join(ctype('w',v) for v in expect)+'};\n'
        driver+=f'''for(unsigned int i=0;i<{len(xs)};++i)
           for(unsigned int j=0;j<{len(ys)};++j)
             if(lp_bw_{tag}(a_{l}[i],a_{r}[j])!=want_{tag}[i*{len(ys)}+j])return 77;
'''
for k,(_,width,signed,values) in types.items():
    expect=[uint64(~x,width,signed) for x in values]
    observations+=len(expect)
    driver+='const u64 not_'+k+'[]={'+','.join(ctype('w',v) for v in expect)+'};\n'
    driver+=f'for(unsigned int i=0;i<{len(values)};++i)if(lp_bw_not_{k}(a_{k}[i])!=not_{k}[i])return 78;\n'
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def ops_for(name):
        return [op for at,(size,op) in decoded.items() if includes(funcs[name],at,size)]
    shape={32:0,64:0}
    for l,r in pairs:
        width,_=model(l,r)
        registers='rax,rcx' if width==64 else 'eax,ecx'
        for op in ops:
            words=ops_for(f'lp_bw_{op}_{l}{r}')
            assert [w for w in words if w.startswith(op+' ')]==[op+' '+registers],words
            shape[width]+=1
    for k,(_,width,_,_) in types.items():
        words=ops_for(f'lp_bw_not_{k}')
        assert [w for w in words if w.startswith('not ')]==['not '+('rax' if width==64 else 'eax')]
        shape[width]+=1
    assert 'setl al' in ops_for('lp_bw_rank') and 'setb al' in ops_for('lp_bw_sign')
    expected={'lp_bw_left','lp_bw_right'}
    assert len(relocs)==2 and {symbols[info>>32]['name'] for _,info,_ in relocs}==expected
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 for off,info,addend in relocs)
    return shape

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-bits-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_bitwise.o driver.o
	$(LINKER) -o $@ $^
lp64_bitwise.o: lp64_bitwise.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_bitwise.d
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
    dep=b'lp64_bitwise.o: lp64_bitwise.c local/lp64_transport.h\n'
    assert (w/'lp64_bitwise.d').read_bytes()==dep
    shape=audit(w/'lp64_bitwise.o')
    assert shape=={32:14,64:38}
    for name in (source,'driver.o','lp64_bitwise.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT','lp64_bitwise.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('rank',rank,'int lp_bw_rank(i64 x,unsigned int y){u64 v=y;return (x|v)<0;}',71),
        ('sign',sign,'int lp_bw_sign(i64 x,u64 y){i64 v=y;return (x|v)<0;}',72),
        ('high',high,'u64 lp_bw_high(u64 x,u64 y){unsigned int a=x,b=y;return a^b;}',73),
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
    for name in ('app','lp64_bitwise.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app','lp64_bitwise.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_bitwise.o'}
    assert (w/'lp64_bitwise.d').read_bytes()==dep
    assert (w/'lp64_bitwise.o').read_bytes()!=(out/'lp64_bitwise.o').read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/'lp64_bitwise.o',out/'edited.o')
    (out/'original.h').write_bytes(original)

    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    refused=[]
    for source_text,msg,gcc_status in (
        ('unsigned long f(unsigned long x){x|=1;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){x%=7;return x;}', 'outside scalar transport',0),
        ('void v(void);int f(void){return ~v();}', 'expected an integer value',1),
        ('struct P{int a,b;};int f(struct P x){return x&1;}','expected an integer value',1),
    ):
        (w/'boundary.c').write_text(source_text+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([source_text+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,typePairs=len(pairs),valueObservations=observations,
            opWidths=shape,validMutations=controls,refused=refused,
            baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/'lp64_bitwise.o').read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
