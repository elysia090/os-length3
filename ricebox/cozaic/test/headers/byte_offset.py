#!/usr/bin/env python3
"""One checked byte-pointer offset at a direct typed call argument."""
from argparse import ArgumentParser
from hashlib import sha256
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p=ArgumentParser(description=__doc__)
for name in ('compiler','baseline','reference-root','tokenizer','results'):
    p.add_argument('--'+name,type=Path,required=True)
a=p.parse_args()
cli,old,root,tokenizer,out=(p.resolve() for p in (a.compiler,a.baseline,a.reference_root,a.tokenizer,a.results))
out.mkdir(parents=True,exist_ok=True)
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for key in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
            'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(key,None)
empty={**env,'PATH':''}
linker=env.get('CC_LINKER','cc')
argv=['-MMD','-c','unit.c']
quote=b'#include "subject.h"\r\n'
crlf=lambda b:b.replace(b'\n',b'\r\n')
digest=lambda b:sha256(b).hexdigest()
rows,links=[],[]

def run(cmd,d=out,*,status=0,options=env):
    r=subprocess.run([str(x) for x in cmd],cwd=d,env=options,capture_output=True,timeout=30)
    assert r.returncode==status,(cmd,r.returncode,r.stdout,r.stderr)
    return r

def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for f,b in files.items():
        (d/f).write_bytes(b)

def tokens(raw,d):
    write(d,{'tokens.i':raw})
    lines=run([tokenizer,'-fsyntax-only','-x','cpp-output','-Xclang','-dump-tokens','tokens.i'],d).stderr.splitlines()
    assert all(b'\tLoc=<' in s for s in lines)
    return [s.split(b'\t',1)[0] for s in lines if not s.startswith(b'eof ')]

gcc,make=(root/'usr/bin'/s for s in ('gcc','make'))
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror']

w=(here.parents[2]/'toolchain/word.h').read_bytes().splitlines(keepends=True)
line=lambda n:w[n-1]
real=b''.join(line(n) for n in (10,12,14,16,19,23,*range(54,64)))+\
    b'void lower_entry(u8 *d, const u8 *s, u32 n) { lower(d,s,n); }\n'
assert (len(real),digest(real))==(735,'422643e5ecb8bef27051f08b16f830c5d2b012239559e6af5d7ec908991820ec')
reference_token_count=215
base_hold=line(13)+line(14)+line(18)+line(21)+b'''u16 load16_entry(const u8 *p) { return ld16(p); }
void store16_entry(u8 *p, u16 v) { st16(p,v); }
'''
integer='expected an integer value'
held=b''
base_dep=b'unit.o: unit.c\n'

def admitted(name,files,*,modes=(2,),same=False,location=False):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,options=empty).stdout
    assert pp==run([old,'-E','-P','unit.c'],d,options=empty).stdout
    write(d,{'unit.i':pp})
    run([cli,*argv],d,options=empty)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==dep
    tok=tokens(pp,d)
    assert tok==tokens(run([*ref,'-E','-P','unit.c'],d).stdout,d)
    if name=='original':assert len(tok)==reference_token_count
    for opt in modes:
        run([*ref,f'-O{opt}',*argv,'-MT','unit.o','-MF','reference.d','-o',f'gcc{opt}.o'],d)
        assert (d/'reference.d').read_bytes()==dep
    blob=(d/'unit.o').read_bytes()
    if same:
        run([old,*argv,'-o','old.o','-MT','unit.o'],d,options=empty)
        assert (d/'old.o').read_bytes()==blob and (d/'old.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if location:
        row.update(locate=[pp.index(b'd + i,')+5],
                   locations=[dict(file='subject.h',line=15,column=44)])
    rows.append(row)
    return blob

def rejected(name,source,line,col,reason,*,mapped=False,old_at=None):
    d=out/name
    files={'unit.c':quote,'subject.h':crlf(source)} if mapped else {'unit.c':source}
    where='subject.h' if mapped else 'unit.c'
    write(d,{**files,'unit.o':held,'unit.d':base_dep})
    for compiler,expected,f in ((old,old_at or (line,col,reason),'old.err'),
                                (cli,(line,col,reason),'error.txt')):
        l,c,msg=expected
        r=run([compiler,*argv],d,options=empty,status=1)
        assert not r.stdout and r.stderr==f'{where}:{l}:{c}: error: {msg}\n'.encode(),(name,r.stderr,expected)
        assert (d/'unit.o').read_bytes()==held and (d/'unit.d').read_bytes()==base_dep
        assert not list(d.glob('.cozaic-*.tmp'))
        write(d,{f:r.stderr})
    rows.append(dict(name=name,inputs=list(files),phase='object',error=dict(file=where,line=line,column=col,reason=reason)))

def binary(name):
    path=out/name/'unit.o'
    raw,sections,symbols,rel=read_et_rel(path)
    sec=next(s for s in sections if s['name']=='.text')
    text=section_bytes(raw,sec)
    ops=decode_text(path,text)
    funcs={s['name']:s for s in symbols if s['type']==2 and s['section']==sec['index']}
    code={name:[(at,text[at:at+n],op) for at,(n,op) in sorted(ops.items()) if includes(fn,at,n)]
          for name,fn in funcs.items()}
    return raw,text,symbols,rel,funcs,code

held=admitted('hold',{'unit.c':base_hold},same=True)
assert digest(held)=='a87fcde62168c8a1b3ca0735d66f97770d0e4a208ea61698f8ce854159f82ad9'
orig=admitted('original',{'unit.c':real},modes=(0,2))
before=out/'predecessor'
write(before,{'unit.c':real})
r=run([old,*argv],before,options=empty,status=1)
assert r.stderr==b'unit.c:15:44: error: expected an integer value\n' and not r.stdout
assert not list(before.glob('unit.[od]'))
write(before,{'old.err':r.stderr,'unit.o':held,'unit.d':base_dep})
s=run([old,*argv],before,options=empty,status=1)
assert s.stderr==r.stderr and (before/'unit.o').read_bytes()==held and (before/'unit.d').read_bytes()==base_dep
assert admitted('header',{'unit.c':quote,'subject.h':crlf(real)},location=True)==orig
edit=real.replace(b'lower8(ld64(s + i))',b'ld64(s + i)')
assert admitted('edited',{'unit.c':quote,'subject.h':crlf(edit)},location=True)!=orig
grouped=real.replace(b'd + i',b'(d) + (i)').replace(b's + i',b'((s)) + ((i))')
assert admitted('grouped-operands',{'unit.c':grouped})==orig

bridge=line(14)+line(12)+b'''
u32 step(u32 x);
void saw_mut(u8 *p);
void saw_const(const u8 *p);
void saw_slot(u32,u32,u32,u32,u32,u32,u8 *);
void pass_offsets(u8 *d,const u8 *s,u32 a,u32 b){
    saw_mut((d) + step(a));
    saw_const(s + (step(b)));
    saw_slot(1u,2u,3u,4u,5u,6u,d + (0u^0u));
}
'''
admitted('bridge',{'unit.c':bridge},modes=(0,2))
admitted('bare',{'unit.c':line(14)+b'''
void saw_mut(u8 *p);
void saw_const(const u8 *p);
void forward(u8 *d,const u8 *s){saw_mut(d);saw_const(s);}
'''},same=True)
raw,text,syms,rel,fn,code=binary('original')
assert not rel and [s['name'] for s in syms if s['type']==2 and s['bind']==0]==['ld64','st64','lower8','lower']
steps={at:b.hex() for at,b,_ in code['lower']}
assert {at:steps[at] for at in (0x1a2,0x1a8,0x1bb,0x1c1)}=={
    0x1a2:'8b85e8ffffff',0x1a8:'480385f8ffffff',
    0x1bb:'8b85e8ffffff',0x1c1:'480385f0ffffff'}
assert sum(x.startswith('480385') for x in steps.values())==2
sites=lambda name:[at+5+int.from_bytes(b[1:],'little',signed=True)
                   for at,b,_ in code[name] if len(b)==5 and b[0]==0xe8]
assert sites('lower')==[fn[k]['value'] for k in ('ld64','lower8','st64')]
assert sites('lower_entry')==[fn['lower']['value']]
original_relocations=len(rel)
_,_,syms,rel,_,bridge_code=binary('bridge')
assert [(syms[info>>32]['name'],info&0xffffffff,add) for _,info,add in rel]==[
    (sym,4,-4) for sym in ('step','saw_mut','step','saw_const','saw_slot')]
ops=[b.hex() for at,b,_ in bridge_code['pass_offsets']]
fused=[s for s in ops if s.startswith('480385')]
assert fused==['480385f8ffffff','480385f0ffffff','480385f8ffffff']
for b in fused[:2]:assert ops[ops.index(b)-1]=='89c0'
assert '4889442430' in ops

driver='driver.o'
stdout='expected.stdout'
run([*ref,'-O2','-c',here/'byte_offset_driver.c','-o',driver])
write(out,{stdout:b'455 defined lower cases, 64 typed address pairs, 128 index effects; complete bytes and slot seven OK\n'})
def link(name,subject,bridge_part,*,args=(),status=0):
    exe=out/('app-'+name)
    parts=[subject,bridge_part]
    run([linker,driver,*['/'.join(x) for x in parts],'-o',exe])
    r=run([exe,*args],status=status)
    assert not r.stderr and r.stdout==(b'' if status else (out/stdout).read_bytes())
    if any(f=='unit.o' for _,f in parts):
        links.append(dict(name=name,parts=parts,args=args,status=status))

for x,y in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    link(f'{x}-{y}',('original',x),('bridge',y))
link('edit',('edited','unit.o'),('bridge','unit.o'),args=('edited',))
link('defined-mutation',('edited','unit.o'),('bridge','unit.o'),status=5)

with tempfile.TemporaryDirectory(prefix='cozaic-byte-offset-') as tmp:
    d=Path(tmp)
    write(d,{'unit.c':quote,'subject.h':crlf(real),'bridge.c':bridge,driver:(out/driver).read_bytes()})
    (d/'Makefile').write_text('''app: unit.o bridge.o driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d bridge.d
''')
    for f in d.iterdir():os.utime(f,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app',f'COZAIC={cli}',f'LINKER={linker}']
    products=('app','unit.o','bridge.o','driver.o')
    run(cmd,d)
    assert run(['./app'],d).stdout==(out/stdout).read_bytes()
    for ep,changed in ((1700000001,True),(1700000003,False)):
        for name in products:os.utime(d/name,(ep,ep))
        run([*cmd,'-q'],d)
        write(d,{'subject.h':crlf(edit if changed else real)})
        os.utime(d/'subject.h',(ep+1,ep+1))
        run([*cmd,'-q'],d,status=1)
        run(cmd,d)
        run([*cmd,'-q'],d)
        assert run(['./app',*(['edited'] if changed else [])],d).stdout==(out/stdout).read_bytes()
        assert {n for n in products if (d/n).stat().st_mtime_ns!=ep*10**9}=={'app','unit.o'}
        assert (d/'unit.d').read_bytes()==b'unit.o: unit.c subject.h\n'
        assert (d/'unit.o').read_bytes()==(out/('edited' if changed else 'original')/'unit.o').read_bytes()

ptr='expected matching const unsigned char * argument'
integer='expected an integer value'
unsupported='unsupported or missing expression'
caller='void f(const unsigned char *p,unsigned i){%s}\n'
callee='void sink(const unsigned char *);\n'
const_ctx=callee+caller
def add(name,marked,reason=integer):
    a,b=marked.split('@')
    pos=(a.count('\n')+1,len(a)-a.rfind('\n'))
    rejected(name,(a+b).encode(),*pos,reason,mapped=name=='chain')
for name,expr in [
 ('signed-index','sink(p+1@);'),('wide-index','sink(p+1UL@);'),
 ('reversed','sink(i+p@);'),('whole-grouped','sink((p+i@));'),
 ('chain','sink(p+i@+2u);'),('ptr-difference','sink(p+i@-p);'),
 ('compared','sink(p+i@==p);'),('choice','sink(p+i@?p:p);'),
 ('assigned','sink(p+i@=i);'),('subscript','sink((p+i@)[0u]);'),
 ('unproven-tail','sink(p+i@;'),('late-rhs','sink(p+i@+unknown());'),
]:
    add(name,const_ctx%expr)
add('ignored',caller%'p+i@;')
add('condition',caller%'if(p+i@)return;')
add('for-update',caller%'for(;0;p+i@){}')
add('return','unsigned long f(const unsigned char *p,unsigned i){return p+i@;}\n')
add('cast','unsigned long f(const unsigned char *p,unsigned i){return (unsigned long)(p+i@);}\n')
add('initializer','void f(const unsigned char *p,unsigned i){unsigned a=p+i@;}\n')
add('unknown-rhs',const_ctx%'sink(p+@unknown());','unknown function')
add('inc-root',const_ctx%'sink(p@+++i);','increment needs a writable scalar lvalue')
add('mismatch','void sink(unsigned char *);\n'+caller%'sink(p+i@);')
add('not-borrowed','void sink(const char *);\nvoid f(const char *p,unsigned i){sink(p+i@);}\n')
add('wrong-arity','void sink(void);\n'+caller%'sink(p+i@);')
add('late-public',caller%'sink(p+i@);'+callee)
add('late-private',caller%'@sink(p+i);'+'static void sink(const unsigned char *p){}\n',
    'static inline function is not yet visible')
add('late-bare',caller%'@sink(p);'+callee,'pointer forwarding requires a visible function declaration')
add('shadow',const_ctx%'{unsigned p=i;sink(p+1u@);}',ptr)
add('load-not-call',caller%'unsigned long v;__builtin_memcpy(&v,p@+i,8);',
    'expected , after fixed byte copy source')
add('store-not-call','void f(unsigned char *p,unsigned i,unsigned long v){__builtin_memcpy(p@+i,&v,8);}\n',
    'expected , after fixed byte copy destination')

# A now-valid first positional offset must not conceal a later bad call.
d=const_ctx%'sink(p+i,0u);'
col=d.splitlines()[1].index('sink(')+1
oldcol=d.splitlines()[1].index('p+i,')+4
rejected('admitted-then-arity',d.encode(),2,col,'wrong number of call arguments',
         old_at=(2,oldcol,integer))
archive_count=1
report=dict(originalBytes=len(real),rawSHA=digest(real),tokenCount=reference_token_count,
            elfBytes=len(raw),textBytes=len(text),objectSHA=digest(raw),additions=2,
            addressBytesEach=7,exactPrivateCalls=4,relocations=original_relocations,
            definedLowerCases=455,definedAddressPairs=64,indexEffects=128,slotSeven=True,
            fixtures=len(rows),workerLinks=len(links),rejections=sum('error' in r for r in rows),
            exactOldRejections=sum('error' in r for r in rows)-archive_count,
            archivedLaterFailure=archive_count,linkMatrix=9,pureGcc=4,
            selectiveMake=True,definedMutation=True)
for key,obj in [('manifest',rows),('links',links),('native',report)]:
    write(out,{key+'.json':(json.dumps(obj,indent=2)+'\n').encode()})
print(json.dumps(report))
