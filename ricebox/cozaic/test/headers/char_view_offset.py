#!/usr/bin/env python3
"""Verify closed named offsets at visible const-char call parameters."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import words_frontier as frontier

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes

parser = argparse.ArgumentParser(description=__doc__)
for flag in ('compiler', 'baseline', 'reference-root', 'tokenizer', 'results'):
    parser.add_argument('--' + flag, type=Path, required=True)
a = parser.parse_args()
cli, old, root, clang, out = (getattr(a, n).resolve() for n in
                              ('compiler', 'baseline', 'reference_root', 'tokenizer', 'results'))
out.mkdir(parents=True, exist_ok=False)
env = {k:v for k,v in os.environ.items() if k not in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT',
                                                       'MAKEFLAGS','MAKEFILES','MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH':''}
gcc = root/'usr/bin/gcc'
ref = [gcc, '--sysroot='+str(root), '-B'+str(root/'usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0')+'/',
       '-B'+str(root/'usr/bin')+'/', '-std=c17','-pedantic-errors']
def run(args, d=out, code=0, e=env):
    r=subprocess.run(list(map(str,args)),cwd=d,env=e,capture_output=True,timeout=60)
    assert r.returncode==code, (d,args,r.returncode,r.stdout,r.stderr)
    return r
assert run([gcc,'-dumpmachine']).stdout==b'x86_64-alpine-linux-musl\n'
assert run([gcc,'-dumpfullversion']).stdout==b'16.2.0\n'
make=root/'usr/bin/make'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert sha256(word).hexdigest()=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
o=(here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
starts=b''.join(o[34:38])
authentic=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
           b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+starts+b'\n'+b''.join(o[191:209])+
           b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert sha256(authentic).hexdigest()=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
unit=b'#include "word.h"\n'+starts+b'''
int marker_at(u8 *dst,const u8 *src,u32 n,u64 j) {
  u8 *p=dst;
  if(j>n || n-j<5UL) return 0;
  lower(p,src,n);
  return starts((const char *)p + j, "<http");
}
'''
assert b'starts((const char *)p + j, "<http")' in authentic
pressure=b'''typedef unsigned char u8; typedef unsigned long u64;
int observe(const char *,u64);
int last(u64,u64,u64,u64,u64,u64,const char *);
int index_first(u8 *aa,u8 *bb,u64 j,int choose) {
  u8 *p=aa; if(choose) p=bb;
  const u64 ord=j;
  return observe((const char *)p+ord,j);
}
int index_last(u8 *aa,u64 k) {
  u8 *q=aa;
  return last(1UL,2UL,3UL,4UL,5UL,6UL,(const char*)q+k);
}
'''
rows,raw,links,objects=[],[],[],{}
msg='const-qualified automatic/parameter types outside subset'
def diag(stderr):
    m=re.fullmatch(rb'([^\n:]+):(\d+):(\d+): error: ([^\n]+)\n',stderr)
    assert m,stderr
    return dict(file=m[1].decode(),line=int(m[2]),column=int(m[3]),reason=m[4].decode())
def prepare(name,files):
    d=out/name;d.mkdir()
    for k,v in files.items():(d/k).write_bytes(v)
    s=run([cli,'-E','-P','unit.c'],d,e=strict).stdout
    assert run([old,'-E','-P','unit.c'],d,e=strict).stdout==s
    (d/'unit.i').write_bytes(s)
    return d,s
def tokens(pp,d,f):
    (d/f).write_bytes(pp)
    r=run([clang,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens',f],d)
    return [line.split(b'\t',1)[0] for line in r.stderr.splitlines()]
def accepted(name,files,prior=msg):
    d,pp=prepare(name,files)
    if prior:
        prev=run([old,'-MMD','-c','unit.c'],d,1,strict)
        assert diag(prev.stderr)['reason']==prior and not (d/'unit.o').exists() and not (d/'unit.d').exists()
    run([cli,'-MMD','-c','unit.c'],d,e=strict)
    objects[name]=(d/'unit.o').read_bytes()
    if not prior:
        run([old,'-MMD','-MT','unit.o','-c','unit.c','-o','old.o'],d,e=strict)
        assert (d/'old.o').read_bytes()==objects[name] and (d/'old.d').read_bytes()==(d/'unit.d').read_bytes()
    gp=run([*ref,'-E','-P','unit.c'],d).stdout
    assert tokens(pp,d,'coz.i')==tokens(gp,d,'gcc.i')
    for opt in (0,2):
        run([*ref,'-O'+str(opt),'-fPIE','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c','-o',f'gcc{opt}.o'],d)
        assert (d/'gcc.d').read_bytes()==(d/'unit.d').read_bytes()==('unit.o: '+' '.join(files)+'\n').encode()
    rows.append(dict(name=name,inputs=list(files),pp='unit.i',object='unit.o'))
accepted('word-route',{'unit.c':unit,'word.h':word})
accepted('edited',{'unit.c':unit.replace(b'"<http"',b'"<htXp"'),'word.h':word})
accepted('pressure',{'unit.c':pressure})
accepted('old-closed',{'unit.c':unit.replace(b' + j,',b','),'word.h':word},prior=None)
accepted('renamed',{'unit.c':pressure.replace(b' ord',b' advance').replace(b'+ord',b'+advance').replace(b'+k)',b'+k /* end */)')})
def rejected(name,body,old_why=msg,new_why=None,*,mapped=False,raw_ok=True,any_prior=False):
    files=({'unit.c':b'#include "bad.h"\r\n','bad.h':body.replace(b'\n',b'\r\n')} if mapped else {'unit.c':body})
    d,pp=prepare(name,files)
    prev=run([old,'-MMD','-c','unit.c'],d,1,strict)
    modern=run([cli,'-MMD','-c','unit.c'],d,1,strict)
    past=diag(prev.stderr); failure=diag(modern.stderr)
    if not any_prior: assert past['reason']==old_why,(name,past)
    if new_why:assert failure['reason']==new_why,(name,failure)
    else: assert prev.stderr==modern.stderr,(name,past,failure)
    assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
    (d/'unit.o').write_bytes(objects['word-route']);(d/'unit.d').write_bytes(b'prior.o: prior.h\n')
    assert run([cli,'-MMD','-c','unit.c'],d,1,strict).stderr==modern.stderr
    assert (d/'unit.o').read_bytes()==objects['word-route'] and (d/'unit.d').read_bytes()==b'prior.o: prior.h\n'
    assert not list(d.glob('.cozaic-*.tmp'))
    if body==authentic:
        assert (past['line'],past['column'])==(20,52) and f"{failure['line']}:{failure['column']}"==frontier.position
    rows.append(dict(name=name,inputs=list(files),phase='object',error=failure))
    if raw_ok and not mapped:
        assert pp==body
        lines=pp.splitlines(keepends=True)
        at=sum(map(len,lines[:failure['line']-1]))+failure['column']-1
        raw.append(dict(name=name,source=pp.decode(),why=failure['reason'],offset=at))
    return failure
rejected('untouched',authentic,new_why=frontier.reason)
header=b'typedef unsigned char u8; int seen(const char *); '
begin=header+b'int f(u8 *seed,unsigned long off){u8 *base=seed; '
cast=b'(const char *)base'
for n,expr in [
        ('literal',cast+b'+1UL'),('arith',cast+b'+off+off'),('group-index',cast+b'+(off)'),
        ('expr-index',cast+b'+off*1UL'),('sub',cast+b'-off'),('group-view',b'('+cast+b')+off'),
        ('index-call',cast+b'+word()'),('index-missing',cast+b'+absent'),('comma-incorrect',cast+b'+off;0')]:
    rejected(n,begin+b'return seen('+expr+b');}\n')
for n,t in [('signed',b'long'),('wrong-rank',b'unsigned long long'),('u32',b'unsigned int')]:
    rejected(n,begin+b'{'+t+b' off=1; return seen('+cast+b'+off);}}\n')
rejected('base-formal',header+b'int f(u8 *base,unsigned long off){return seen('+cast+b'+off);}\n')
rejected('base-shadow',begin+b'{unsigned int base=1u;return seen('+cast+b'+off);}}\n')
rejected('physical-shadow',begin+b'{unsigned int off=1u;return seen('+cast+b'+off);}}\n',mapped=True)
for n,suffix in [('eof-plus',b'+'),('eof-id',b'+off')]:
    rejected(n,begin+b'return seen('+cast+suffix+b'\n',any_prior=True)
# k constants in the flat sum require 2k-1 rows, + 1 per preceding !.
# Leave exactly zero or one free row before the new two-node offset.
for n,k,not_count in [('cap-zero',4096,0),('cap-one',4095,1)]:
    body=(b'int ck(int, const char *); int f(unsigned char *seed,unsigned long i){unsigned char *base=seed; return ck('+
          b'!'*not_count+b'+'.join([b'0']*k)+b', (const char *)base+i);}\n')
    f=rejected(n,body,new_why='expression too complex')
    assert body[f['column']-1:f['column']]==b')'
# Decode the actual instruction boundaries and register/frame displacements in
# both distinct call paths; do not scan .text substrings or count ABI plumbing.
raw_elf,secs,syms,_=read_et_rel(out/'pressure/unit.o')
text=section_bytes(raw_elf,next(q for q in secs if q['name']=='.text'))
decoded=run([root/'usr/bin/objdump','-d',out/'pressure/unit.o']).stdout
ins={int(m[1],16):bytes.fromhex(m[2].decode()) for m in re.finditer(rb'^\s*([0-9a-f]+):\s*((?:[0-9a-f]{2} )+)\s*\t\S',decoded,re.M)}
pairs={}
for name,index,base in [('index_first',-48,-40),('index_last',-16,-24)]:
    fn=next(s for s in syms if s['name']==name)
    val=lambda k:k.to_bytes(4,'little',signed=True)
    load=b'\x48\x8b\x85'+val(index); add=b'\x48\x03\x85'+val(base)
    found=[a for a,code in ins.items() if fn['value']<=a<fn['value']+fn['size'] and
           code==load and ins.get(a+7)==add and text[a:a+14]==load+add]
    assert len(found)==1,(name,found,decoded)
    pairs[name]={'offset':found[0],'bytes':(load+add).hex()}
want=b'defined_offset_prefix_cases=17810\n'; want_high=b'high_base=0000000100000000 checked=51\n'
(out/'expected.stdout').write_bytes(want);(out/'expected-high.stdout').write_bytes(want_high)
for mode in ('driver','high'):
    src=here/('char_view_offset_driver.c' if mode=='driver' else 'char_view_offset_high.c')
    for opt in (0,2):
        flags=['-mcmodel=large','-fPIC'] if mode=='high' else ['-fPIE']
        run([*ref,'-O'+str(opt),*flags,'-c',src,'-o',out/f'{mode}{opt}.o'])
def linked(name,part,opt,pie,*,high=False,status=0):
    flags=['-pie'] if pie=='pie' else ['-static','-no-pie']
    if high:flags+=['-Wl,--section-start=.proof_high=0x100000000']
    image=out/'check'
    run([*ref,*flags,'-Wl,-z,text',out/(('high' if high else 'driver')+str(opt)+'.o'),out/name/part,'-o',image])
    assert int.from_bytes(image.read_bytes()[16:18],'little')==(3 if pie=='pie' else 2)
    r=run([image],code=status)
    assert r.stdout==(b'' if status else want_high if high else want) and not r.stderr
    links.append(dict(names=[name],parts=[part],driver=opt,pie=pie,status=status,args=[],high=high))
for opt in (0,2):
    for part in ('unit.o',f'gcc{opt}.o'):
        for pie in ('pie','no-pie'):linked('word-route',part,opt,pie)
        linked('pressure',part,opt,'no-pie',high=True)
# Independent positive mutation of the input program, with valid extra storage.
# The oracle must distinguish an off-by-one implementation on an active trial.
wrong=unit.replace(b'(const char *)p + j,',b'(const char *)p + j + 1UL,')
assert wrong!=unit
(out/'wrong.c').write_bytes(wrong)
run([*ref,'-O2','-fPIE','-I',out/'word-route','-c',out/'wrong.c','-o',out/'wrong.o'])
run([*ref,'-pie',out/'driver0.o',out/'wrong.o','-o',out/'mutant'])
assert run([out/'mutant'],code=51).stdout==b''
run([*ref,'-O2','-fsanitize=undefined','-fsanitize-undefined-trap-on-error',
     here/'char_view_offset_driver.c',out/'word-route/unit.c','-o',out/'ref-trap'])
assert run([out/'ref-trap']).stdout==want
# Make's dependency file must actually rebuild the affected unit, not its driver.
d=out/'make';d.mkdir()
for k in ('unit.c','word.h'):(d/k).write_bytes((out/'word-route'/k).read_bytes())
(d/'consumer.o').write_bytes((out/'driver0.o').read_bytes())
(d/'Makefile').write_text('app: consumer.o unit.o\n\t$(GCC) $(LFLAGS) -pie -Wl,-z,text $^ -o $@\n'
    'unit.o: unit.c\n\t$(COZAIC) -MMD -c unit.c -o unit.o\n-include unit.d\n')
argv=[make,'-rR','-s','COZAIC='+str(cli),'GCC='+str(gcc),'LFLAGS='+' '.join(map(str,ref[1:4]))]
run([*argv,'app'],d);run([*argv,'-q','app'],d)
assert (d/'unit.o').read_bytes()==objects['word-route'] and run([d/'app'],d).stdout==want
for f in ('unit.c','word.h','unit.o','unit.d','app','consumer.o'):os.utime(d/f,(1700000000,1700000000))
with (d/'word.h').open('ab') as f:f.write(b'\n/* marker */\n')
os.utime(d/'word.h',(1700000001,1700000001))
run([*argv,'-q','app'],d,1);run([*argv,'app'],d);run([*argv,'-q','app'],d)
assert (d/'consumer.o').stat().st_mtime_ns==1700000000000000000
assert (d/'unit.o').stat().st_mtime_ns>1700000001000000000 and (d/'unit.o').read_bytes()==objects['word-route']
assert run([d/'app'],d).stdout==want
record=dict(fixtures=len(rows),rejects=len(rows)-len(objects),oracleCases=17810,wrongOffsetExit=51,
            mappedIdentities=51,wordsOfFirst=frontier.position,homePairs=pairs,selectiveMake=True)
for f,body in [('manifest',rows),('raw',raw),('links',links),('native',record)]:
    (out/(f+'.json')).write_text(json.dumps(body,indent=2)+'\n')
(out/'reference-root.txt').write_text(str(root)+'\n')
print(json.dumps(record,indent=2))
