#!/usr/bin/env python3
"""Explicit long suffix, compact payload, and pinned ordinary codegen."""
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
host=env.get('CC_LINKER','cc')
stem='lp64_literal_suffix'
source=stem+'.c'
header='local/lp64_transport.h'
original=(here/'fixture'/header).read_bytes()
ricebox=here.parents[2]
align='n = (n + 7) & ~7ul;'
allocation='512 + (4ul << d->p2) * d->max'
assert align in (ricebox/'you/src/rg/ignore.h').read_text()
assert allocation in (ricebox/'you/src/re/dfa.h').read_text()
dfa=allocation.replace('d->p2','p2').replace('d->max','max')
suffixes=['l','L']+[u+l if order else l+u for l,u,order in itertools.product('lL','uU',(0,1))]
forms=list(itertools.product(('4294967295','037777777777','0xffffffff'),suffixes))

alignment=f'u64 lp_lit_align(u64 n){{{align}return n;}}'
rank='int lp_lit_rank(int x){return x+1L<0u;}'
fixture=f'#include "{header}"\n'+f'''
{alignment}
{rank}
u64 lp_lit_dfa(unsigned int p2,unsigned int max){{return {dfa};}}
int lp_lit_unsigned_rank(int x){{return x+1UL<0u;}}
u64 lp_lit_shift(void){{return 1L<<32;}}
u64 lp_lit_shift_unsigned(void){{return 1uL<<63;}}
u64 lp_lit_count(u64 x){{return x>>1L;}}
unsigned int lp_lit_narrow(void){{return 0xffffffffL;}}
u64 lp_lit_zero(void){{return 0L;}}
u64 lp_lit_stamp(u64 x){{return (x+LP_STAMP)&~7UL;}}
'''
driver=f'#include "{header}"\n'
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
u64 lp_lit_align(u64),lp_lit_dfa(unsigned int,unsigned int),lp_lit_count(u64);
u64 lp_lit_shift(void),lp_lit_shift_unsigned(void),lp_lit_zero(void),lp_lit_stamp(u64);
unsigned int lp_lit_narrow(void);
int lp_lit_rank(int),lp_lit_unsigned_rank(int);
'''
for index,(digits,suffix) in enumerate(forms):
    unsigned='u' in suffix.lower()
    nominal='unsigned long' if unsigned else 'long'
    lit=digits+suffix
    fixture+=f'u64 lp_lit_v_{index}(void){{return {lit};}}\n'
    fixture+=f'u64 lp_lit_t_{index}(void){{return ~{lit}+(~{lit}<0);}}\n'
    driver+=f'u64 lp_lit_v_{index}(void),lp_lit_t_{index}(void);\n'
    driver+=f'_Static_assert(_Generic({lit},{nominal}:1,default:0),"literal type");\n'
driver+='''
int main(int argc,char **argv){
    (void)argv;
    if(lp_lit_align(0x100000001UL)!=0x100000008UL)return 122;
    if(lp_lit_rank(-2)!=1||lp_lit_unsigned_rank(-2)!=0)return 123;
    if(lp_lit_shift()!=(1UL<<32)||lp_lit_shift_unsigned()!=(1UL<<63)||
       lp_lit_count(1UL<<63)!=(1UL<<62))return 124;
    if(lp_lit_narrow()!=0xffffffffu||lp_lit_zero()!=0)return 125;
    if(lp_lit_stamp((1UL<<36)+2)!=(1UL<<36)+(argc==2?16UL:8UL))return 126;
'''
for index,(_,suffix) in enumerate(forms):
    bit=0 if 'u' in suffix.lower() else 1
    driver+=f'if(lp_lit_v_{index}()!=0xffffffffUL||lp_lit_t_{index}()!=0xffffffff0000000{bit}UL)return 127;\n'
align_inputs=(0,1,7,8,9,2**31,2**32+3,2**63+2,2**64-1)
for n in align_inputs:
    driver+=f'if(lp_lit_align({n}UL)!={((n+7)&~7)%2**64}UL)return 128;\n'
dfas=list(itertools.product((0,1,4,8,31,32,63),(0,1,1234,2**32-1)))
for power,max_ in dfas:
    driver+=f'if(lp_lit_dfa({power}u,{max_}u)!={(512+(4<<power)*max_)%2**64}UL)return 129;\n'
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def lines(name):
        return [(at,word) for at,(size,word) in decoded.items() if includes(funcs[name],at,size)]
    def exact(name,mnemonic,hexbytes):
        tail=bytes.fromhex(hexbytes)
        matches=[at for at,word in lines(name) if word==mnemonic]
        assert len(matches)==1 and code[matches[0]:matches[0]+len(tail)]==tail,(name,lines(name))
    for index,(_,suffix) in enumerate(forms):
        exact(f'lp_lit_v_{index}','mov eax,0xffffffff','b8 ff ff ff ff')
        signed='u' not in suffix.lower()
        assert len([word for _,word in lines(f'lp_lit_t_{index}') if word=='not rax'])==2
        cond='setl' if signed else 'setb'
        assert any(word==cond+' al' for _,word in lines(f'lp_lit_t_{index}'))
    exact('lp_lit_narrow','mov eax,0xffffffff','b8 ff ff ff ff')
    assert not any(word=='mov eax,eax' for _,word in lines('lp_lit_narrow'))
    exact('lp_lit_align','not rax','48 f7 d0')
    exact('lp_lit_dfa','shl rax,cl','48 d3 e0')
    exact('lp_lit_shift','shl rax,0x20','48 c1 e0 20')
    exact('lp_lit_shift_unsigned','shl rax,0x3f','48 c1 e0 3f')
    exact('lp_lit_count','shr rax,1','48 d1 e8')
    assert not relocs

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-literal-suffix-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_literal_suffix.o driver.o
	$(LINKER) -o $@ $^
lp64_literal_suffix.o: lp64_literal_suffix.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_literal_suffix.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'integer literal outside 32-bit subset' in bad.stderr,bad.stderr
        dwords='unsigned int same(void){return 0xffffffffu;}\nint eq(int x){return x<0100;}\n'
        (w/'dwords.c').write_text(dwords)
        run([base,'-c','dwords.c','-o','baseline.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'baseline.o').read_bytes()
        (w/'dwords.c').write_text(dwords.replace('0xffffffffu','0xffffffffL'))
        run([cozaic,'-c','dwords.c','-o','projected.o'],w,settings=strict)
        assert (w/'projected.o').read_bytes()==(w/'baseline.o').read_bytes()

    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_literal_suffix.o: lp64_literal_suffix.c local/lp64_transport.h\n'
    assert (w/(stem+'.d')).read_bytes()==dep
    audit(w/(stem+'.o'))
    for name in (source,'driver.o',stem+'.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT',stem+'.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('width',alignment,alignment.replace('7ul','7u'),122),
        ('rank',rank,rank.replace('1L','1UL'),123),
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
    literal_errors=[(s,0) for s in ('4294967296L','0x100000000ul','040000000000LU','1LL','1ULL','2147483648')]
    literal_errors+=[(s,1) for s in ('1lL','1Ulu','1LLuL','1LU.0','1L2','1LUname')]
    for snippet,msg,gcc_status in (
        *[(f'long f(void){{return {s};}}','integer literal outside 32-bit subset',ref_status)
          for s,ref_status in literal_errors],
        ('long f(void){return 08L;}', 'invalid digit in octal integer literal',1),
        ('long f(void){return -4294967296L;}', 'integer literal outside 32-bit subset',0),
        ('enum { A=1L };int f(void){return A;}', 'expected one integer or earlier enumerator',0),
        ('int d=1L;', 'expected scalar integer initializer',0),
        ('int f(void){int a[2L];return 0;}', 'expected constant array length',0),
        ('#define A 1L\nlong f(void){return A;}', 'macro value must be a single integer',0),
    ):
        (w/'boundary.c').write_text(snippet+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([snippet+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,literalForms=len(forms),valueAndTypeChecks=2*len(forms),
            alignCases=len(align_inputs),dfaCases=len(dfas),validMutations=controls,
            refused=refused,baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/(stem+'.o')).read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
