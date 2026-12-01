#!/usr/bin/env python3
"""Pinned GCC-to-Cozaic LP64 transport, Make and physical refusal checks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

p=argparse.ArgumentParser(description=__doc__)
for name in ('compiler','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=True)
p.add_argument('--baseline',type=Path)
p.add_argument('--typedef-baseline',type=Path,help='also check complete pinned stdint.h with the pre-change compiler')
p.add_argument('--half-baseline',type=Path,help='preserve exact pre-U16 typedef-only controls')
args=p.parse_args()
cozaic,root,out=map(Path.resolve,(args.compiler,args.reference_root,args.results))
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}

def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,
                     capture_output=True,timeout=20)
    assert r.returncode==expected,(argv,r.returncode,r.stdout,r.stderr)
    return r

gcc=root/'usr/bin/gcc'
make=root/'usr/bin/make'
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0'),(target,version)
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-O2']
defines=run([*ref,'-dM','-E','-x','c','/dev/null']).stdout.splitlines()
assert all(m in defines for m in (b'#define __SIZEOF_LONG__ 8',b'#define __SIZEOF_INT__ 4'))
here=Path(__file__).resolve().parent
fixture=here/'fixture'
ricebox=here.parents[2]
source='lp64_transport.c'
header='local/lp64_transport.h'
original=(fixture/source).read_bytes()
typedefs=(fixture/header).read_bytes()
word=(ricebox/'toolchain/word.h').read_bytes()
lines=b'typedef unsigned long u64;\ntypedef long i64;\n'
assert lines in word and lines in typedefs

out.mkdir(parents=True,exist_ok=True)
host=env.get('CC_LINKER','cc')
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/source).write_bytes(original)
    (w/header).write_bytes(typedefs)
    shutil.copyfile(here/'lp64_driver.c',w/'driver.c')
    (w/'Makefile').write_text('''app: lp64_transport.o driver.o
	$(LINKER) -o $@ $^
lp64_transport.o: lp64_transport.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_transport.d
''')
    for f in (header,source,'driver.c','Makefile'):
        os.utime(w/f,(1700000000,1700000000))
    if args.baseline:
        prev=run([args.baseline.resolve(),'-c',source],w,expected=1,settings=strict)
        assert b'local/lp64_transport.h:2:18: error: C keyword' in prev.stderr,prev.stderr
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    run(cmd,w)
    run(['./app'],w)
    run([*cmd,'-q'],w)
    obj=(w/'lp64_transport.o').read_bytes()
    dep=b'lp64_transport.o: lp64_transport.c local/lp64_transport.h\n'
    assert (w/'lp64_transport.d').read_bytes()==dep
    for f in ('driver.o','lp64_transport.o'):
        shutil.copyfile(w/f,out/f)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT','lp64_transport.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w)
    run(['./ref'],w)

    # Keep the original symbols, bodies and dependencies apart from spelling.
    direct=re.sub(rb'\bu64\b',b'unsigned long int',original)
    direct=re.sub(rb'\bi64\b',b'long int',direct)
    assert direct!=original
    (w/'direct.c').write_bytes(direct)
    run([cozaic,'-c','direct.c','-o','direct.o'],w,settings=strict)
    assert obj==(w/'direct.o').read_bytes()

    # This legal, same-signature change crosses INT_MAX. The width is still
    # 64 but the source is unsigned; the signed-extension test must catch it.
    begin=b'lp_widen_signed(int x) { return x; }'
    end=b'lp_widen_signed(int x) { unsigned int v = x; return v; }'
    mutated=original.replace(begin,end)
    assert original.count(begin)==1 and mutated!=original
    (w/'mutant.c').write_bytes(mutated)
    run([cozaic,'-c','mutant.c','-o','mutant.o'],w,settings=strict)
    run([*ref,'-c','mutant.c','-o','ref-mutant.o'],w)
    for name in ('mutant','ref-mutant'):
        run([host,'driver.o',name+'.o','-o',name],w)
        run(['./'+name],w,expected=5)
    shutil.copyfile(w/'mutant.o',out/'mutant.o')
    (out/'mutant.c').write_bytes(mutated)

    outputs=('app','lp64_transport.o','driver.o')
    for f in outputs:os.utime(w/f,(1700000001,1700000001))
    (w/header).write_bytes(typedefs.replace(b'LP_STAMP 13u',b'LP_STAMP 14u'))
    os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1)
    run(cmd,w)
    run(['./app','edited'],w)
    run([*cmd,'-q'],w)
    assert {f for f in outputs if (w/f).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_transport.o'}
    assert (w/'lp64_transport.d').read_bytes()==dep
    edited=(w/'lp64_transport.o').read_bytes()
    assert edited!=obj
    (out/'lp64-edited.o').write_bytes(edited)
    (out/'lp64-edited.h').write_bytes((w/header).read_bytes())
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w)
    run(['./ref','edited'],w)

    # All source lines are ASCII and @ marks the expected physical byte.
    operator='64-bit integer operation outside scalar transport'
    # width_casts.py archives the old explicit cross-width refusals.
    controls=(
        ('divide-assign','void f(long x){x/=1@;}',operator,0),
        ('remainder-assign','void f(long x){x%=2@;}',operator,0),
        ('prefix-change','void f(long x){++x@;}',operator,0),
        ('compound-left','void f(long x){x+=1@;}',operator,0),
        ('compound-right','void f(int x,long y){x+=y@;}',operator,0),
        ('postfix','void f(long x){x++@;}',operator,0),
        ('choice','long f(int q,long x){return q?x:1@;}',operator,0),
        ('index','int f(long x){int a[2];a[1]=7;return a[x@];}',operator,0),
        ('array','long f(long x){long @a[2];return x;}', 'arrays of 64-bit integers',0),
        ('global','long @x=1;', 'only int/unsigned scalar global data is supported',0),
        ('pair','struct Words { long @wide; int narrow; };', 'pair members must be two',0),
        ('suffix','long f(void){return @1lL;}', 'integer literal outside 32-bit subset',1),
        ('long-long','long long @long f(void){return 1;}', 'expected declaration name',1),
        ('keyword','int @long=1;', 'expected declaration name',1),
        ('parameter-type','long f(unsigned long);long @f(long x){return x;}',
         'conflicting parameter type',1),
        ('return-type','unsigned long f(int);long @f(int x){return x;}',
         'conflicting function declaration',1),
    )
    (w/'boundary.c').write_text('#include "boundary.h"\n')
    (w/'boundary.h').write_text('int ok(void){return 1;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    retained=[(w/f).read_bytes() for f in ('boundary.o','boundary.d')]
    negatives=[]
    for name,marked,reason,gcc_status in controls:
        column=marked.index('@')+1
        spelling='// preceding line\r\n'+marked.replace('@','')+'\r\n'
        (w/'boundary.h').write_bytes(spelling.encode())
        bad=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert not bad.stdout and bad.stderr.startswith(
            f'boundary.h:2:{column}: error: '.encode()) and reason.encode() in bad.stderr,(name,bad.stderr)
        assert retained==[(w/f).read_bytes() for f in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-bad.o'],w,expected=gcc_status)
        negatives.append(dict(name=name,header=spelling,line=2,column=column,reason=reason))
    (out/'lp64-negatives.json').write_text(json.dumps(negatives,indent=2)+'\n')
    assert not list(w.rglob('.cozaic-*.tmp'))
    h=lambda data:hashlib.sha256(data).hexdigest()
    result=dict(referenceGCC=version,referenceTarget=target,types=[32,64],
                vectors=dict(wide=8,narrow=7),registers=6,firstSpill=7,
                object=h(obj),editedObject=h(edited),directSpellingIdentical=True,
                prototypeAndGrammarRefusals=len(negatives),validSourceMutationExit=5)
    (out/'native.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result))

def scalar_typedefs(previous):
    bundle=out/'scalar-typedefs'
    names=['unit.c','inc/stdint.h','inc/bits/alltypes.h','inc/bits/stdint.h']
    pinned={name:(root/'usr/include'/name[4:]).read_bytes() for name in names[1:]}
    assert hashlib.sha256(pinned[names[1]]).hexdigest()=='b6e77f1611e56cf499233172cab8bc09c0f7d937f3daa5ad552e1712fc6663e5'
    seeds=b'''#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
'''
    unit=seeds+b'''#include <stdint.h>
extern uint64_t peer(uint64_t);
uint64_t shifted(uint64_t x){return peer((x >> UINT64_C(2)) ^ UINT64_C(17));}
uint32_t high(void){return UINT32_MAX;}
'''
    plain=b'''typedef unsigned long uint64_t;
typedef unsigned int uint32_t;
extern uint64_t peer(uint64_t);
uint64_t shifted(uint64_t x){return peer((x >> 2UL) ^ 17UL);}
uint32_t high(void){return (0xffffffffu);}
'''
    driver=b'''unsigned long shifted(unsigned long);
unsigned int high(void);
unsigned long peer(unsigned long x){return x ^ 0x8000000000000017UL;}
int main(int argc,char **argv){(void)argv;unsigned long v=0xf10000000000000cUL;
return shifted(v) != (((v >> 2) ^ 17UL) ^ 0x8000000000000017UL)
       || high() != (argc==1 ? 0xffffffffU : 0xfffffffeU);}
'''
    options=['-Iinc']
    system=[*ref,'-nostdinc','-undef']
    results=[]
    def inputs(w,files):
        for k,v in files.items():
            f=w/k;f.parent.mkdir(parents=True,exist_ok=True);f.write_bytes(v)
    def record(name,src,extra=None,include=False):
        paths={'unit.c':src,**(extra or {})}
        w=bundle/name
        inputs(w,paths)
        row=dict(name=name,inputs=list(paths))
        if include:row.update(includeRoot='inc',deps=list(paths))
        return w,row,(options if include else [])
    def accepted(name,src,extra=None,include=False):
        w,row,opts=record(name,src,extra,include)
        pp=run([cozaic,*opts,'-E','-P','unit.c'],w,settings=strict).stdout
        (w/'unit.i').write_bytes(pp)
        run([cozaic,*opts,'-c','unit.c','-MMD'],w,settings=strict)
        run([*system,*opts,'-c','unit.c','-o','gcc.o','-MMD','-MT','unit.o'],w)
        dep=('unit.o: '+' '.join(row['inputs'])+'\n').encode()
        assert (w/'unit.d').read_bytes()==dep and (w/'gcc.d').read_bytes().replace(b'\\\n',b' ').split()==dep.split()
        row.update(pp='unit.i',object='unit.o')
        results.append(row)
        return w
    stock=accepted('stock',unit,pinned,True)
    before=run([previous,*options,'-c','unit.c'],stock,expected=1,settings=strict)
    assert before.stderr==b'inc/bits/alltypes.h:96:9: error: C keyword outside the implemented grammar\n'
    (stock/'direct.c').write_bytes(plain)
    run([previous,'-c','direct.c'],stock,settings=strict)
    original=(stock/'unit.o').read_bytes()
    dep=(stock/'unit.d').read_bytes()
    assert original==(stock/'direct.o').read_bytes() and len(original)==960
    assert hashlib.sha256(original).hexdigest()=='138f77dc7af9b0b062cf35b2637ba6c442003426ab4cc6d37410c0b27455f994'
    assert sum(line.startswith(b'typedef') for line in (stock/'unit.i').read_bytes().splitlines())==28
    (bundle/'driver.c').write_bytes(driver)
    run([*ref,'-c','driver.c','-o','driver.o'],bundle)
    def link(w,extra):
        for tag,obj in [('cozaic','unit.o'),('gcc','gcc.o')]:
            run([host,bundle/'driver.o',obj,'-o',tag],w)
            run(['./'+tag]+(extra or []),w)
    link(stock,[])

    raw=pinned[names[1]]
    edit=raw.replace(b'#define UINT32_MAX (0xffffffffu)',b'#define UINT32_MAX (0xfffffffeu)')
    assert len(edit)==len(raw) and edit!=raw
    edited=accepted('edited',unit,{**pinned,names[1]:edit},True)
    assert original!=(edited/'unit.o').read_bytes()
    link(edited,['edited'])
    with tempfile.TemporaryDirectory(prefix='cozaic-stdint-make-') as tmp:
        w=Path(tmp)
        inputs(w,{'unit.c':unit,**pinned,'driver.c':driver})
        (w/'Makefile').write_text('''app: unit.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -Iinc -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d
''')
        epoch=1700000000
        for f in w.rglob('*'):
            if f.is_file():os.utime(f,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
             'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
        run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()==original and (w/'unit.d').read_bytes()==dep
        for f in ('app','unit.o','driver.o'):os.utime(w/f,(epoch+1,epoch+1))
        (w/names[1]).write_bytes(edit);os.utime(w/names[1],(epoch+2,epoch+2))
        run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()==(edited/'unit.o').read_bytes() and (w/'unit.d').read_bytes()==dep
        assert [(w/f).stat().st_mtime!=epoch+1 for f in ('app','unit.o','driver.o')]==[True,True,False]

    wide_spell=b'signed f(signed x){signed int y=x;return y;}\nsigned long g(signed long int x){return x;}\n'
    w=accepted('signed-synonyms',wide_spell)
    (w/'direct.c').write_bytes(wide_spell.replace(b'signed f',b'int f').replace(b'signed x',b'int x')
                               .replace(b'signed int',b'int').replace(b'signed long',b'long'))
    run([previous,'-c','direct.c'],w,settings=strict)
    assert (w/'unit.o').read_bytes()==(w/'direct.o').read_bytes()
    code=b'int result(void){return 7;}\n'
    table=b'typedef signed short N0;\n'+b''.join(f'typedef N{i-1} N{i};\n'.encode() for i in range(1,48))
    w=accepted('full-equal-typedefs',table+b'typedef short int N47;\n'*3+code)
    (w/'direct.c').write_bytes(code)
    run([previous,'-c','direct.c'],w,settings=strict)
    assert (w/'unit.o').read_bytes()==(w/'direct.o').read_bytes()
    accepted('aliases-and-tag',b'typedef signed char N; typedef N M; typedef signed char M;\n'
             b'struct N {int N, other;};\nint local(void){struct N a={7,9};return a.N;}\n')
    accepted('future-typedef',b'int f(void){int Future=7;return Future;}\ntypedef short Future;\n')

    narrow='narrow integer types are supported only in scalar typedef declarations'
    def reject(name,marked,why,gstatus=0,extra=None,include=False,header=False):
        mark=marked.index(b'@')
        where='types.h' if header else 'unit.c'
        line=marked[:mark].count(b'\n')+1
        col=mark-marked.rfind(b'\n',0,mark)
        data=marked.replace(b'@',b'')
        if header:
            src=b'#include "types.h"\n'
            extra={'types.h':data,**(extra or {})}
        else:src=data
        w,row,opts=record(name,src,extra,include)
        inputs(w,{'unit.o':original,'unit.d':dep})
        bad=run([cozaic,*opts,'-c','unit.c','-MMD'],w,expected=1,settings=strict)
        assert not bad.stdout and bad.stderr==f'{where}:{line}:{col}: error: {why}\n'.encode(),(name,bad.stderr)
        assert (w/'unit.o').read_bytes()==original and (w/'unit.d').read_bytes()==dep
        assert not list(w.glob('.cozaic-*.tmp'))
        run([*system,*opts,'-fsyntax-only','unit.c'],w,expected=gstatus)
        row.update(phase='object',error=dict(file=where,line=line,column=col,reason=why))
        results.append(row)
        return w
    def old_half(w,old_marked,*,where='types.h',include=False):
        prior=w/'pre-half'
        orig=old_marked.replace(b'@',b'')
        assert (w/where).read_bytes()==orig
        files={where:orig,'unit.o':original,'unit.d':dep}
        if where=='types.h':files['unit.c']=(w/'unit.c').read_bytes()
        if include:files.update(pinned)
        inputs(prior,files)
        mark=old_marked.index(b'@')
        line=old_marked[:mark].count(b'\n')+1
        col=mark-old_marked.rfind(b'\n',0,mark)
        result=run([args.half_baseline.resolve(),*(options if include else []),'-c','unit.c','-MMD'],
                   prior,expected=1,settings=strict)
        assert not result.stdout and result.stderr==f'{where}:{line}:{col}: error: {narrow}\n'.encode()
        assert (prior/'unit.o').read_bytes()==original and (prior/'unit.d').read_bytes()==dep
        assert not list(prior.glob('.cozaic-*.tmp'))
        (prior/'old.err').write_bytes(result.stderr)

    declared=b'typedef unsigned short N;\r\n'
    for name,sample in [
        ('return',b'@TYPE f(void){return 1;}'),('argument',b'int f(@TYPE n){return n;}'),
        ('prototype',b'int f(@TYPE);'),('global',b'@TYPE data=1;'),
        ('array',b'int f(void){@TYPE a[2];a[0]=7;return a[0];}'),
        ('local',b'int f(void){@TYPE a=1;return a;}'),
        ('for-init',b'int f(void){for(@TYPE i=0;i<1;++i){}return 0;}'),
        ('cast',b'int f(void){return (@TYPE)7;}'),
        ('pair-comma',b'struct T {@TYPE x,y;};int f(void){return 0;}'),
        ('pair-second',b'struct T {int x;@TYPE y;};int f(void){return 0;}')]:
        for label,spelling in [('alias',b'N'),('raw',b'unsigned short')]:
            name_id=name+'-'+label
            old_marked=declared+sample.replace(b'TYPE',spelling)+b'\r\n'
            if args.half_baseline and name in ('return','argument','prototype'):
                data=old_marked.replace(b'@',b'')
                if name=='prototype':
                    w=accepted(name_id,b'#include "types.h"\n',{'types.h':data})
                else:
                    marked=data.replace(b';}',b'@;}')
                    reason='expected matching unsigned short value' if name=='return' else 'expected an integer value'
                    w=reject(name_id,marked,reason,header=True)
                old_half(w,old_marked)
            else:
                reject(name_id,old_marked,narrow,header=True)
    old_stock=unit+b'@uint16_t bad(void){return 1;}\n'
    if args.half_baseline:
        w=reject('stock-live-narrow',unit+b'uint16_t bad(void){return 1@;}\n',
                 'expected matching unsigned short value',extra=pinned,include=True)
        old_half(w,old_stock,where='unit.c',include=True)
    else:
        reject('stock-live-narrow',old_stock,narrow,extra=pinned,include=True)
    reject('full-new-typedef',table+b'typedef unsigned short @More;\n'+code,'too many typedef names')
    for tag,spelling in [('sign',b'unsigned char'),('width',b'signed short')]:
        reject('conflict-'+tag,b'typedef signed char N;\ntypedef '+spelling+b' @N;\n'+code,
               'conflicting typedef types',1)
    reject('forward-alias',b'typedef @Later T;\ntypedef short Later;\n'+code,
           'expected int, unsigned int, or declared type name',1)
    reject('ordinary-function',b'int N(void){return 1;}\ntypedef short @N;\n',
           'typedef conflicts with an ordinary declaration',1)
    reject('ordinary-object',b'typedef short N;\nint @N=1;\n',
           'typedef conflicts with an ordinary declaration',1)
    reject('ordinary-enum',b'typedef short N;\nenum {@N=1};\n'+code,
           'enumerator conflicts with an ordinary declaration',1)
    reject('local-shadow',b'typedef short N;\nint f(void){int @N=7;return N;}\n',
           'a typedef name cannot be shadowed in this subset')
    reject('plain-char',b'typedef @char N;\n'+code,'plain char is outside the admitted scalar types')
    reject('duplicate-sign',b'typedef signed @unsigned char N;\n'+code,'expected scalar typedef name',1)
    reject('extra-rank',b'typedef unsigned char @int N;\n'+code,'expected scalar typedef name',1)
    # The lexer runs before type checking. A still-unrecognized keyword
    # keeps its physical diagnostic even if an earlier narrow value would fail.
    w=reject('lexical-precedence',b'int f(void){short x;@float y;return 0;}\n',
             'C keyword outside the implemented grammar')
    pre=run([previous,'-c','unit.c'],w,expected=1,settings=strict)
    assert pre.stderr==b'unit.c:1:13: error: C keyword outside the implemented grammar\n'
    (bundle/'manifest.json').write_text(json.dumps(results,indent=2)+'\n')
    print(f'PASS {len(results)} scalar typedef cases; untouched stdint.h and exact 960-byte LP64 client')

if args.typedef_baseline:
    scalar_typedefs(args.typedef_baseline.resolve())
