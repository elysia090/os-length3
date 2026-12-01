#!/usr/bin/env python3
"""Dynamic shift width/type and defined-domain checks against pinned GCC."""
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
from lp64_values import ctype, types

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
source='lp64_shift.c'
header='local/lp64_transport.h'
original=(here/'fixture'/header).read_bytes()
ricebox=here.parents[2]
tail='x | ((ge_a & ~gt_z & ~x & high) >> 2)'
rotate='x << r | x >> (64 - r)'
assert tail.encode() in (ricebox/'toolchain/word.h').read_bytes()
assert rotate.encode() in (ricebox/'you/src/zoxide.c').read_bytes()
ops={'left':'<<','right':'>>'}
pairs=list(itertools.product(types,repeat=2))
counts={k: ((-1,) if signed else ())+(0,1,2,7,31,32,63,64)+
          ((2**32,) if width==64 else ())
        for k,(_,width,signed,_) in types.items()}

def binary(l,r,op):
    return f'u64 lp_sh_{op}_{l}{r}({types[l][0]} x,{types[r][0]} y)'

def matrix(keys):
    return ''.join(binary(l,r,op)+f'{{return x {spelling} y;}}\n'
                   for l,r in itertools.product(keys,repeat=2)
                   for op,spelling in ops.items())

sixth='u64 lp_sh_sixth(u64 x,unsigned int n){return x<<n;}'
signed_case='i64 lp_sh_signed(i64 x,u64 n){return x>>n;}'
rank='int lp_sh_count_rank(int x,u64 n){return (x>>n)<0;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
{sixth}
{signed_case}
{rank}
u64 lp_sh_lower_tail(u64 x,u64 ge_a,u64 gt_z,u64 high) {{return {tail};}}
u64 lp_sh_rotate(u64 x,int r) {{return {rotate};}}
u64 lp_sh_stamp(u64 x) {{return x>>LP_STAMP;}}
extern u64 lp_sh_value(int);
extern i64 lp_sh_count(int);
u64 lp_sh_once(int a,int b) {{return lp_sh_value(a) >> lp_sh_count(b);}}
'''
driver=f'#include "{header}"\n'
driver+=''.join(binary(l,r,op)+';\n' for l,r in pairs for op in ops)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
_Static_assert((-2L>>1)==-1L && (-2>>1)==-1,"pinned arithmetic right shift");
u64 lp_sh_sixth(u64,unsigned int),lp_sh_rotate(u64,int),lp_sh_stamp(u64),lp_sh_once(int,int);
i64 lp_sh_signed(i64,u64);
int lp_sh_count_rank(int,u64);
u64 lp_sh_lower_tail(u64,u64,u64,u64);
static int left,right;
u64 lp_sh_value(int x){++left;return (u64)(unsigned int)x<<33;}
i64 lp_sh_count(int y){++right;return y;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_sh_sixth(1,32)!=0x100000000UL)return 91;
    if(lp_sh_signed(-0x100000000L,1)!=-0x80000000L)return 92;
    if(lp_sh_count_rank(-2,1)!=1)return 93;
    if(lp_sh_once(1,32)!=2||left!=1||right!=1)return 94;
    if(lp_sh_stamp(1UL<<45)!=(argc==2?1UL<<31:1UL<<32))return 95;
    struct Pair { unsigned int i,j; u64 want; };
'''
for k,(t,_,__,values) in types.items():
    driver+=f'const {t} a_{k}[]={{'+','.join(ctype(k,v) for v in values)+'};\n'
    driver+=f'const {t} c_{k}[]={{'+','.join(ctype(k,v) for v in counts[k])+'};\n'
driver+='''
const unsigned int rotate_counts[]={1,2,31,32,33,63};
for(unsigned int j=0;j<sizeof(a_w)/sizeof(*a_w);++j){
    const u64 x=a_w[j], ge=a_w[(j+1)%8],gt=a_w[(j+2)%8],high=0x8080808080808080UL;
    if(lp_sh_lower_tail(x,ge,gt,high)!=(x | ((ge & ~gt & ~x & high)>>2)))return 96;
    for(unsigned int q=0;q<sizeof(rotate_counts)/sizeof(*rotate_counts);++q){
        const unsigned int r=rotate_counts[q];
        if(lp_sh_rotate(x,r)!=(x<<r | x>>(64-r)))return 97;
    }
}
'''
observations=bad_count=bad_left=0
for l,r in pairs:
    _,width,signed,xs=types[l]
    for op in ops:
        tag=op+'_'+l+r
        valid=[]
        for (i,x),(j,y) in itertools.product(enumerate(xs),enumerate(counts[r])):
            if not 0<=y<width:
                bad_count+=1
                continue
            if op=='left':
                v=x*2**y
                if signed and (x<0 or v>=2**(width-1)):
                    bad_left+=1
                    continue
                if not signed:v%=2**width
            else:
                v=x//2**y  # GCC signed negative right shift is arithmetic
            valid.append(f'{{{i}u,{j}u,{ctype("w",v%2**64)}}}')
        observations+=len(valid)
        driver+='const struct Pair want_'+tag+'[]={'+','.join(valid)+'};\n'
        driver+=f'''for(unsigned int i=0;i<{len(valid)};++i){{
            const struct Pair p=want_{tag}[i];
            if(lp_sh_{tag}(a_{l}[p.i],c_{r}[p.j])!=p.want)return 98;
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
        _,width,signed,_=types[l]
        reg='rax' if width==64 else 'eax'
        for op in ops:
            ins=lines(f'lp_sh_{op}_{l}{r}')
            instruction,mod=('shl',0xe0) if op=='left' else ('sar',0xf8) if signed else ('shr',0xe8)
            match=[at for at,word in ins if word==f'{instruction} {reg},cl']
            assert len(match)==1,(l,r,op,ins)
            at=match[0]
            if width==64: assert code[at-2:at+3]==bytes((0x48,0x91,0x48,0xd3,mod))
            else: assert code[at-1:at+2]==bytes((0x91,0xd3,mod))
            shapes[width]+=1
    assert any(op=='sar eax,cl' for _,op in lines('lp_sh_count_rank'))
    expected={'lp_sh_value','lp_sh_count'}
    assert len(relocs)==2 and {symbols[info>>32]['name'] for _,info,_ in relocs}==expected
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 for off,info,addend in relocs)
    return shapes

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-shift-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_shift.o driver.o
	$(LINKER) -o $@ $^
lp64_shift.o: lp64_shift.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_shift.d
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
    dep=b'lp64_shift.o: lp64_shift.c local/lp64_transport.h\n'
    assert (w/'lp64_shift.d').read_bytes()==dep
    shape=audit(w/'lp64_shift.o')
    assert shape=={32:16,64:16}
    for name in (source,'driver.o','lp64_shift.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT','lp64_shift.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('count',sixth,'u64 lp_sh_sixth(u64 x,unsigned int n){return x<<(n&31);}',91),
        ('sign',signed_case,'i64 lp_sh_signed(i64 x,u64 n){u64 v=x;return v>>n;}',92),
        ('rank',rank,'int lp_sh_count_rank(int x,u64 n){u64 v=x;return (v>>n)<0;}',93),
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
    for name in ('app','lp64_shift.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app','lp64_shift.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_shift.o'}
    assert (w/'lp64_shift.d').read_bytes()==dep
    assert (w/'lp64_shift.o').read_bytes()!=(out/'lp64_shift.o').read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/'lp64_shift.o',out/'edited.o')
    (out/'original.h').write_bytes(original)

    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    refused=[]
    for source_text,msg,gcc_status in (
        ('unsigned long f(unsigned long x){x<<=1;return x;}', 'outside scalar transport',0),
        ('unsigned long f(unsigned long x){return x>>1L;}', 'integer literal outside',0),
        ('void v(void);int f(void){return 1<<v();}', 'expected an integer value',1),
        ('struct P{int a,b;};int f(struct P x){return x>>1;}','expected an integer value',1),
    ):
        (w/'boundary.c').write_text(source_text+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([source_text+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,typePairs=len(pairs),definedEvaluations=observations,
            excludedInvalidCounts=bad_count,excludedSignedLeft=bad_left,
            opWidths=shape,validMutations=controls,refused=refused,
            baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/'lp64_shift.o').read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
