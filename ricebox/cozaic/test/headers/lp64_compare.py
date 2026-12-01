#!/usr/bin/env python3
"""Six comparison operators in all LP64 scalar-type combinations."""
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
macro=run([*ref,'-dM','-E','-x','c','/dev/null']).stdout.splitlines()
assert all(v in macro for v in (b'#define __SIZEOF_INT__ 4',b'#define __SIZEOF_LONG__ 8'))
host=env.get('CC_LINKER','cc')
source='lp64_compare.c'
header='local/lp64_transport.h'
original=(here/'fixture'/header).read_bytes()
types={
    'i':('int',32,True,(0,1,-1,-2**31,2**31-1,8)),
    'u':('unsigned int',32,False,(0,1,8,2**31,2**32-1,2**31-1)),
    'l':('i64',64,True,(0,1,-1,-2**63,2**63-1,2**32,-2**32,8)),
    'w':('u64',64,False,(0,1,8,2**32,2**63,2**64-1,2**32-1,2**32+1)),
}
ops=('<','<=','>','>=','==','!=')
pairs=list(itertools.product(types,repeat=2))

def model(lt,rt):
    # Derive from the representable ranges, not Cozaic's type encoding.
    _,l,ls,_=types[lt]
    _,r,rs,_=types[rt]
    if ls==rs:return max(l,r),ls
    s,u=(l,r) if ls else (r,l)
    return (s,True) if 2**(s-1)-1>=2**u-1 else (max(l,r),False)

def mask(x,y,n,signed):
    if not signed:x,y=x%2**n,y%2**n
    return sum(flag<<k for k,flag in enumerate((x<y,x<=y,x>y,x>=y,x==y,x!=y)))

def ctype(k,value):
    _,n,signed,_=types[k]
    suffix=('' if signed else 'U')+('L' if n==64 else '')
    if signed and value==-2**(n-1):return f'(-{2**(n-1)-1}{suffix}-1{suffix})'
    return str(value)+suffix

def declaration(l,r):
    return f'int lp_cmp_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def body(l,r):
    result=' | '.join(f'((x {op} y)<<{i})' for i,op in enumerate(ops))
    return declaration(l,r)+' {return '+result+';}\n'

rank='int lp_cmp_rank(i64 x,unsigned int y){return x<y;}'
sign='int lp_cmp_sign(i64 x,u64 y){return x<y;}'
width='int lp_cmp_high(u64 x,u64 y){return x!=y;}'
program=f'#include "{header}"\n'+''.join(body(l,r) for l,r in pairs)+f'''
{rank}
{sign}
{width}
/* The two signed comparisons in toolchain/word.h's loop. */
int lp_cmp_word(i64 i) {{return (i>0) + 2*(i>8);}}
int lp_cmp_stamp(u64 x) {{return x==LP_STAMP;}}
extern i64 lp_cmp_left(int);
extern u64 lp_cmp_right(int);
int lp_cmp_once(int x,int y) {{return lp_cmp_left(x)<lp_cmp_right(y);}}
'''
driver=f'#include "{header}"\n'+''.join(declaration(l,r)+';\n' for l,r in pairs)+'''
_Static_assert(sizeof(int)==4 && sizeof(long)==8, "pinned target LP64");
int lp_cmp_rank(i64,unsigned int),lp_cmp_sign(i64,u64),lp_cmp_high(u64,u64);
int lp_cmp_word(i64),lp_cmp_stamp(u64),lp_cmp_once(int,int);
static int left,right;
i64 lp_cmp_left(int x){++left;return x;}
u64 lp_cmp_right(int y){++right;return (u64)y;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_cmp_rank(-1L,0xffffffffU)!=1)return 41;
    if(lp_cmp_sign(-1L,1UL)!=0)return 42;
    if(lp_cmp_high(0UL,0x100000000UL)!=1)return 43;
    if(lp_cmp_word(0)!=0||lp_cmp_word(1)!=1||lp_cmp_word(8)!=1||
       lp_cmp_word(9)!=3||lp_cmp_word(-0x100000000L)!=0)return 44;
    if(lp_cmp_once(-1,1)!=0||lp_cmp_once(5,6)!=1||left!=2||right!=2)return 45;
    unsigned int stamp=argc==2?14:13;
    if(!lp_cmp_stamp(stamp)||lp_cmp_stamp(stamp+1))return 46;
'''
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'
observations=0
for l,r in pairs:
    xs,ys=types[l][3],types[r][3]
    table=[mask(x,y,*model(l,r)) for x,y in itertools.product(xs,ys)]
    observations+=len(table)*len(ops)
    driver+='const unsigned char want_'+l+r+'[]={'+','.join(map(str,table))+'};\n'
    driver+=f'''for(unsigned int i=0;i<{len(xs)};++i)
       for(unsigned int j=0;j<{len(ys)};++j)
          if(lp_cmp_{l}{r}(a_{l}[i],a_{r}[j])!=want_{l}{r}[i*{len(ys)}+j])return 47;
'''
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['section']==text['index']}
    counts={32:0,64:0}
    for l,r in pairs:
        model_width,model_sign=model(l,r)
        name=f'lp_cmp_{l}{r}'
        ops_in=[op for at,(size,op) in sorted(decoded.items()) if includes(funcs[name],at,size)]
        cc=('setl','setle','setg','setge') if model_sign else ('setb','setbe','seta','setae')
        assert [op for op in ops_in if op.startswith('set')]==[s+' al' for s in (*cc,'sete','setne')],name
        expected_cmp='cmp rcx,rax' if model_width==64 else 'cmp ecx,eax'
        assert [op for op in ops_in if op.startswith('cmp ')]==[expected_cmp]*6,name
        assert ops_in.count('movzx eax,al')==6,name
        counts[model_width]+=6
    symbols_by_reloc={symbols[info>>32]['name'] for _,info,_ in relocs}
    assert len(relocs)==2 and symbols_by_reloc=={'lp_cmp_left','lp_cmp_right'}
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 for off,info,addend in relocs)
    return counts

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-cmp-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(program)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_compare.o driver.o
	$(LINKER) -o $@ $^
lp64_compare.o: lp64_compare.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_compare.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'64-bit integer operation outside scalar transport' in bad.stderr,bad.stderr
        (w/'dwords.c').write_text(''.join(body(l,r) for l,r in pairs if l in 'iu' and r in 'iu'))
        run([base,'-c','dwords.c','-o','baseline.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c','-o','dwords.o'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'baseline.o').read_bytes()
    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    assert (w/'lp64_compare.d').read_bytes()==b'lp64_compare.o: lp64_compare.c local/lp64_transport.h\n'
    shapes=audit(w/'lp64_compare.o')
    assert shapes=={32:24,64:72}
    for name in (source,'driver.o','lp64_compare.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('rank',rank,'int lp_cmp_rank(i64 x,unsigned int y){u64 z=y;return x<z;}',41),
        ('sign',sign,'int lp_cmp_sign(i64 x,u64 y){i64 z=y;return x<z;}',42),
        ('high',width,'int lp_cmp_high(u64 x,u64 y){unsigned int a=x,b=y;return a!=b;}',43),
    ):
        assert program.count(from_)==1
        c=name+'.c'
        (w/c).write_text(program.replace(from_,to))
        run([cozaic,'-c',c],w,settings=strict)
        run([*ref,'-c',c,'-o','ref-'+name+'.o'],w)
        for refname in (name,'ref-'+name):
            run([host,'driver.o',refname+'.o','-o',refname],w)
            run(['./'+refname],w,expected=expected)
        for ext in ('.c','.o'):shutil.copyfile(w/(name+ext),out/(name+ext))
        controls[name]=expected

    for name in ('app','lp64_compare.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app','lp64_compare.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_compare.o'}
    assert (w/'lp64_compare.d').read_bytes()==b'lp64_compare.o: lp64_compare.c local/lp64_transport.h\n'
    assert not (w/'lp64_compare.o').read_bytes()==(out/'lp64_compare.o').read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/'lp64_compare.o',out/'edited.o')
    (out/'original.h').write_bytes(original)
    refused=[]
    for source_text in ('struct P{int a,b;};int f(struct P x,struct P y){return x==y;}',
                        'void v(void);int f(void){return v()!=1;}'):
        (w/'no.c').write_text(source_text+'\n')
        negative=run([cozaic,'-c','no.c','-o','kept.o'],w,expected=1,settings=strict)
        assert b'expected an integer value' in negative.stderr
        run([*ref,'-c','no.c','-o','ref-unsupported.o'],w,expected=1)
        refused.append([source_text+'\n','expected an integer value'])

record=dict(referenceGCC=version,typePairs=len(pairs),valueComparisons=observations,
            compareWidths=shapes,validMutations=controls,refused=refused,
            baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/'lp64_compare.o').read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
