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
    cast='64-bit integer casts are outside scalar transport'
    controls=(
        ('long-cast','long f(int x){return @(long)x;}',cast,0),
        ('narrow-cast','int f(long x){return @(int)x;}',cast,0),
        ('divide-assign','void f(long x){x/=1@;}',operator,0),
        ('remainder-assign','void f(long x){x%=2@;}',operator,0),
        ('unary-minus','long f(long x){return -x@;}',operator,0),
        ('compound-left','void f(long x){x+=1@;}',operator,0),
        ('compound-right','void f(int x,long y){x+=y@;}',operator,0),
        ('postfix','void f(long x){x++@;}',operator,0),
        ('choice','long f(int q,long x){return q?x:1@;}',operator,0),
        ('index','int f(long x){int a[2];a[1]=7;return a[x@];}',operator,0),
        ('array','long f(long x){long @a[2];return x;}', 'arrays of 64-bit integers',0),
        ('global','long @x=1;', 'only int/unsigned scalar global data is supported',0),
        ('pair','struct Words { long @wide; int narrow; };', 'pair members must be two',0),
        ('suffix','long f(void){return @1LL;}', 'integer literal outside 32-bit subset',0),
        ('long-long','long @long f(void){return 1;}', 'expected declaration name',0),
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
