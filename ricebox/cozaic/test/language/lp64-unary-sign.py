#!/usr/bin/env python3
"""Promoted unary signs, exact carriers, and non-writable plus results."""
import argparse
import hashlib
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
from lp64 import ctype, types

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
stem='lp64_unary_sign'
source=stem+'.c'
header='local/lp64_transport.h'
original=(here.parent/'fixtures/source'/header).read_bytes()
options=(here.parents[2]/'you/src/rg/options.h').read_text()
assert 'strerr(i64 e) {\n  switch (-e)' in options
assert 'for (u64 v = (u64)-e; v || !k; v /= 10)' in options
ops={'plain':'','plus':'+','minus':'-'}

def unary(k,op):
    return f'u64 lp_un_{op}_{k}({types[k][0]} x)'

def matrix(keys):
    return ''.join(unary(k,op)+f'{{return {sign}x;}}\n'
                   for k in keys for op,sign in ops.items())

mag='u64 lp_un_magnitude(i64 e){return -e;}'
rank='int lp_un_rank(void){return -1L<0u;}'
fixture=f'#include "{header}"\n'+matrix(types)+f'''
i64 lp_un_errno(i64 e){{return -e;}}
{mag}
{rank}
int lp_un_unsigned_rank(void){{return -1UL<0u;}}
u64 lp_un_wrap(void){{return -1UL;}}
u64 lp_un_stamp(u64 x){{u64 n=LP_STAMP;return x + -n;}}
u64 lp_un_parentheses(u64 x){{(x)=x+1;return +(x);}}
extern i64 lp_un_signed_provider(int);
extern u64 lp_un_unsigned_provider(int);
i64 lp_un_effect_plus(int x){{return +lp_un_signed_provider(x);}}
u64 lp_un_effect_minus(int x){{return -lp_un_unsigned_provider(x);}}
'''
driver=f'#include "{header}"\n'
driver+=''.join(unary(k,op)+';\n' for k in types for op in ops)
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
i64 lp_un_errno(i64),lp_un_effect_plus(int);
u64 lp_un_magnitude(i64),lp_un_wrap(void),lp_un_stamp(u64),lp_un_parentheses(u64),lp_un_effect_minus(int);
int lp_un_rank(void),lp_un_unsigned_rank(void);
static int calls_plus,calls_minus;
i64 lp_un_signed_provider(int x){++calls_plus;return -4294967296L+x;}
u64 lp_un_unsigned_provider(int x){++calls_minus;return 4294967296UL+(unsigned int)x;}
int main(int argc,char **argv){
    (void)argv;
    if(lp_un_magnitude(-4294967297L)!=4294967297UL)return 131;
    if(lp_un_rank()!=1||lp_un_unsigned_rank()!=0||
       lp_un_wrap()!=0xffffffffffffffffUL)return 132;
    if(lp_un_effect_plus(-3)!=-4294967299L||calls_plus!=1||
       lp_un_effect_minus(3)!=0xfffffffefffffffdUL||calls_minus!=1)return 133;
    if(lp_un_parentheses(0xffffffffffffffffUL)!=0)return 134;
    if(lp_un_stamp(1UL<<42)!=(1UL<<42)-(argc==2?14UL:13UL))return 135;
'''
errno_samples=(-1,-2,-13,-20,-21,-40,-4095)
for e in errno_samples:
    driver+=f'if(lp_un_errno({e}L)!={-e}L||lp_un_magnitude({e}L)!={-e}UL)return 136;\n'
plus_count=minus_count=excluded=0
for k,(_,width,signed,values) in types.items():
    for x in values+((-2**63+1,-4294967297) if k=='l' else ()):
        driver+=f'if(lp_un_plus_{k}({ctype(k,x)})!={ctype("w",x%2**64)})return 137;\n'
        plus_count+=1
        if signed and x==-2**(width-1):
            excluded+=1
            continue
        neg=-x if signed else -x%2**width
        driver+=f'if(lp_un_minus_{k}({ctype(k,x)})!={ctype("w",neg%2**64)})return 138;\n'
        minus_count+=1
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def lines(name):
        return [(at,word) for at,(size,word) in decoded.items() if includes(funcs[name],at,size)]
    def body(name):
        f=funcs[name];return code[f['value']:f['value']+f['size']]
    def neg(name,width):
        instruction='neg rax' if width==64 else 'neg eax'
        enc=b'\x48\xf7\xd8' if width==64 else b'\xf7\xd8'
        matches=[(at,word) for at,word in lines(name) if word.startswith('neg ')]
        assert len(matches)==1 and matches[0][1]==instruction and code[matches[0][0]:matches[0][0]+len(enc)]==enc
    for k,(_,width,__,___) in types.items():
        assert body('lp_un_plus_'+k)==body('lp_un_plain_'+k)
        neg('lp_un_minus_'+k,width)
    assert any(word=='setl al' for _,word in lines('lp_un_rank'))
    assert any(word=='setb al' for _,word in lines('lp_un_unsigned_rank'))
    neg('lp_un_effect_minus',64)
    expected={'lp_un_signed_provider':'lp_un_effect_plus','lp_un_unsigned_provider':'lp_un_effect_minus'}
    assert len(relocs)==2 and {symbols[info>>32]['name'] for _,info,_ in relocs}==set(expected)
    assert all(info&0xffffffff==4 and addend==-4 and code[off-1]==0xe8 and
               includes(funcs[expected[symbols[info>>32]['name']]],off,4) for off,info,addend in relocs)

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-unary-sign-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_unary_sign.o driver.o
	$(LINKER) -o $@ $^
lp64_unary_sign.o: lp64_unary_sign.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_unary_sign.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'64-bit integer operation outside scalar transport' in bad.stderr,bad.stderr
        (w/'dwords.c').write_text(f'#include "{header}"\n'+matrix('iu')+'''
i64 widen_plus(int x){return +x;}
int pair_plus(void){int a[2];a[0]=5;return +a[0];}
''')
        run([base,'-c','dwords.c','-o','previous.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'previous.o').read_bytes()
    identity='''unsigned int project(long x){return +x;}
unsigned long count(unsigned long x){return x>>(+1L);}
extern long next(int);
long effect(int x){return +next(x);}
'''
    (w/'identity.c').write_text(identity)
    run([cozaic,'-c','identity.c','-o','plus.o'],w,settings=strict)
    (w/'identity.c').write_text(identity.replace('+x','x').replace('+1L','1L').replace('+next','next'))
    run([cozaic,'-c','identity.c','-o','plain.o'],w,settings=strict)
    assert (w/'plus.o').read_bytes()==(w/'plain.o').read_bytes()

    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_unary_sign.o: lp64_unary_sign.c local/lp64_transport.h\n'
    assert (w/(stem+'.d')).read_bytes()==dep
    audit(w/(stem+'.o'))
    for name in (source,'driver.o',stem+'.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT',stem+'.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('width',mag,mag.replace('return -e;','unsigned int x=e;return -x;'),131),
        ('rank',rank,rank.replace('1L','1UL'),132),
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
    assert {name for name in ('app',stem+'.o','driver.o')
            if (w/name).stat().st_mtime_ns!=1700000001*10**9}=={'app',stem+'.o'}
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
    assign='assignment needs a writable lvalue'
    invalid_plus=('void f(long x){(+x)=1;}','void f(int x){(+x)=1;}',
                  'int g=1;void f(void){(+g)=1;}','void f(int n){int a[2];(+a[n])=1;}',
                  'struct P{int a,b;};void f(struct P x){(+x.a)=1;}')
    for snippet,msg,gcc_status in (
        *[(s,assign,1) for s in invalid_plus],
        ('void f(int x){(+x)++;}','increment needs a writable scalar lvalue',1),
        ('long f(long x){return ++x;}','outside scalar transport',0),
        ('long f(long x){return x--;}','outside scalar transport',0),
        ('void v(void);int f(void){return +v();}','expected an integer value',1),
        ('struct P{int a,b;};int f(struct P x){return -x;}','expected an integer value',1),
    ):
        (w/'boundary.c').write_text(snippet+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([snippet+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,plusValues=plus_count,minusValues=minus_count,
            excludedSignedMin=excluded,errnoCases=len(errno_samples),validMutations=controls,
            refused=refused,baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/(stem+'.o')).read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
