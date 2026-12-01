#!/usr/bin/env python3
"""Pinned full-header and original source-coordinate checks for macro cuts."""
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
p.add_argument('--baseline',type=Path,help='also check the original refusal and equivalent inline object on the predecessor')
a=p.parse_args()
cozaic,root,out=map(Path.resolve,(a.compiler,a.reference_root,a.results))
baseline=a.baseline.resolve() if a.baseline else None
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}
def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=20)
    assert r.returncode==expected,(argv,r.returncode,r.stdout,r.stderr)
    return r

gcc=root/'usr/bin/gcc'
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert version=='16.2.0',version
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/','-std=c11','-pedantic-errors']
make=root/'usr/bin/make'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
fixture=Path(__file__).resolve().parent/'fixture'
splice=re.compile(rb'\\\r?\n')
def record_tokens(data):
    clean=re.sub(rb'/\*.*?\*/',b' ',data,flags=re.S)
    return re.findall(rb'[A-Za-z_]\w*|\S',clean)
header='local/keyvalq_struct.h'
raw=(root/'usr/include/event2/keyvalq_struct.h').read_bytes()
assert hashlib.sha256(raw).hexdigest()=='353f7341da0baf99451947a814ca97c76f409871bbe2db02fbccdbae0533348a'
assert len(splice.findall(raw))==8
out.mkdir(parents=True,exist_ok=True)
(out/'local').mkdir(exist_ok=True)
(out/header).write_bytes(raw)
entry='event2-preprocess.c'
(out/entry).write_text(f'#include "{header}"\n')
if baseline:
    prev=run([baseline,'-E','-P',entry],out,expected=1,settings=strict)
    assert b'local/keyvalq_struct.h:38:32:' in prev.stderr and not prev.stdout
pp=run([cozaic,'-E','-P',entry],out,settings=strict).stdout
assert record_tokens(pp)==record_tokens(run([*ref,'-E','-P',entry],out).stdout)
assert len(record_tokens(pp))==45
assert pp.count(b'tqe_next')==1
(out/'event2-preprocess.i').write_bytes(pp)

# Exact predecessor artifact match for equivalent source, plus pinned
# GCC behavior and a real numeric Make link/rebuild on raw continued input.
with tempfile.TemporaryDirectory(prefix='cozaic-macro-splice-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    source='macro_continued.c'
    local_header='local/macro_continued.h'
    shutil.copy(fixture/source,w/source)
    h=(fixture/local_header).read_bytes()
    (w/local_header).write_bytes(h)
    driver='''#include <string.h>
int macro_continued(int);
unsigned macro_continued_paste(void);
int main(int argc,char **argv) {
    return macro_continued(2)!=(argc==2 && !strcmp(argv[1],"edit")?6:5) ||
           macro_continued_paste()!=8u;
}
'''
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: macro_continued.o driver.o
	$(LINKER) -o $@ $^
macro_continued.o: macro_continued.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include macro_continued.d
''')
    for name in (source,local_header,'driver.c','Makefile'):
        os.utime(w/name,(1700000000,1700000000))
    host=env.get('CC_LINKER','cc')
    commands=[make,'-rR','--no-print-directory','app','COMPILER='+str(cozaic),'LINKER='+host]
    run(commands,w);run(['./app'],w);run([*commands,'-q'],w)
    obj=(w/'macro_continued.o').read_bytes()
    dep=b'macro_continued.o: macro_continued.c local/macro_continued.h\n'
    assert (w/'macro_continued.d').read_bytes()==dep
    run([*ref,'-c',source,'-o','reference.o','-MMD','-MF','reference.d','-MT','macro_continued.o'],w)
    assert (w/'reference.d').read_bytes()==dep
    run([host,'driver.c','reference.o','-o','reference'],w)
    run(['./reference'],w)
    expanded=run([cozaic,'-E','-P',source],w,settings=strict).stdout
    assert record_tokens(expanded)==record_tokens(run([*ref,'-E','-P',source],w).stdout)
    (w/local_header).write_bytes(splice.sub(b'',h))
    run([baseline or cozaic,'-c',source,'-o','inline.o'],w,settings=strict)
    assert (w/'inline.o').read_bytes()==obj
    assert run([baseline or cozaic,'-E','-P',source],w,settings=strict).stdout==expanded
    (w/local_header).write_bytes(h.replace(b'\n',b'\r\n'))
    run([cozaic,'-c',source,'-o','crlf.o'],w,settings=strict)
    assert (w/'crlf.o').read_bytes()==obj
    assert run([cozaic,'-E','-P',source],w,settings=strict).stdout==expanded
    outputs=('app','macro_continued.o','driver.o')
    for name in outputs:os.utime(w/name,(1700000001,1700000001))
    changed=h.replace(b'(b))',b'(b) + 1)')
    assert changed!=h
    (w/local_header).write_bytes(changed)
    os.utime(w/local_header,(1700000002,1700000002))
    run([*commands,'-q'],w,expected=1)
    run(commands,w);run(['./app','edit'],w);run([*commands,'-q'],w)
    assert {x for x in outputs if (w/x).stat().st_mtime_ns!=1700000001*10**9}=={'app','macro_continued.o'}
    assert (w/'macro_continued.o').read_bytes()!=obj and (w/'macro_continued.d').read_bytes()==dep
    run([*ref,'-c',source,'-o','reference.o'],w)
    run([host,'driver.c','reference.o','-o','reference'],w)
    run(['./reference','edit'],w)
    # Preserve the existing had-include-then-diagnose ordering: invalid
    # physical cuts must be detected before a missing include is read.
    safe=b'int ordinary(void){return 1;}\n'
    (w/'bad.c').write_bytes(safe)
    run([cozaic,'-c','bad.c','-MMD'],w,settings=strict)
    kept=[(w/f).read_bytes() for f in ('bad.o','bad.d')]
    # Each case is a complete root. Column counts are physical bytes.
    candidates=[
        (b'#define F() foo\\\nbar\n',1,16,'retained whitespace'),
        (b'#define F() "inner \\\n text"\n',1,20,'outside quoted tokens and comments'),
        (b'#define F() "inner'+b'\\\\'+b'\r\n text"\r\n',1,20,'outside quoted tokens and comments'),
        (b'#define F() 0 /* comment \\\n comment */\n',1,26,'outside quoted tokens and comments'),
        (b'#define F() 0 // comment \\\n #define HIDDEN 2\n',1,26,'outside quoted tokens and comments'),
        (b'#define F() 0 // comment \\\n x\\\ny\n',1,26,'outside quoted tokens and comments'),
        (b'#define F(x) x \\\n',1,16,'requires a continued line'),
        (b'#define F \\\n (a)\n',1,11,'line splicing is supported only in #if or #elif expressions'),
    ]
    negatives=[]
    for text,line,col,reason in candidates:
        b=b'#include "missing.h"\r\n'+text
        (w/'bad.c').write_bytes(b)
        diag=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
        assert diag.stderr.startswith(f'bad.c:{line+1}:{col}: error: '.encode()) and reason.encode() in diag.stderr,(b,diag.stderr)
        assert not diag.stdout and kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
        negatives.append({'source':b.decode(),'line':line+1,'column':col,'reason':reason})
    # Parser-owned diagnostics still point into the original continuation.
    a=b'#define F(x, \\\r\n  7) x\r\n'
    (w/'bad.c').write_bytes(a)
    bad=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
    assert b'bad.c:2:3: error: expected function macro parameter name' in bad.stderr,bad.stderr
    assert kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
    negatives.append({'source':a.decode(),'line':2,'column':3,'reason':'expected function macro parameter name'})
    (out/'macro-cut-negatives.json').write_text(json.dumps(negatives,indent=2)+'\n')
print('PASS GCC 16.2/Make 4.4.1: 45 original libevent header tokens, 5→6 isolated rebuild, exact inline ELF/PP, CRLF and failure coordinates')
