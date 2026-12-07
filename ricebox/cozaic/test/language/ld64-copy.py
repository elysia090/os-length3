#!/usr/bin/env python3
"""Fixed-width byte-copy receipts on exact word.h routines and linked objects."""
from argparse import ArgumentParser
from hashlib import sha256
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p=ArgumentParser(description=__doc__)
for key in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+key,type=Path,required=True)
p.add_argument('--ld32-baseline',type=Path)
p.add_argument('--store-baseline',type=Path)
p.add_argument('--half-baseline',type=Path)
a=p.parse_args()
cli,old,root,out=(p.resolve() for p in (a.compiler,a.baseline,a.reference_root,a.results))
out.mkdir(parents=True,exist_ok=True)
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for key in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
            'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(key,None)
strict={**env,'PATH':''}
linker=env.get('CC_LINKER','cc')
compile_unit=['-MMD','-c','unit.c']
rows,links,objects=[],[],{}
quote=b'#include "subject.h"\r\n'
crlf=lambda b:b.replace(b'\n',b'\r\n')
hash_of=lambda b:sha256(b).hexdigest()
read=lambda d,k:(d/k).read_bytes()

def run(cmd,d=out,*,opts=env,status=0):
    r=subprocess.run([str(x) for x in cmd],cwd=d,env=opts,capture_output=True,timeout=30)
    assert r.returncode==status,(cmd,r.returncode,r.stdout,r.stderr)
    return r

def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for k,v in files.items():
        (d/k).write_bytes(v)

gcc,make=(root/'usr/bin'/k for k in ('gcc','make'))
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',
     f'-B{root}/usr/bin/','-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror']
word=(here.parents[2]/'toolchain/word.h').read_bytes().splitlines(keepends=True)
types=word[9]+word[13]
real=types+word[15]+b'u64 load_entry(const u8 *p) { return ld64(p); }\n'
assert len(real)==186 and hash_of(real)=='761ccd5e1857343e266f8ac6c7934255523338a45f29767e9df7af86d48044f2'
history=out/'predecessor'
write(history,{'unit.c':real})
r=run([old,*compile_unit],history,opts=strict,status=1)
assert not r.stdout and r.stderr==b'unit.c:3:46: error: unknown function\n'
assert not (history/'unit.o').exists() and not (history/'unit.d').exists()
write(history,{'old.err':r.stderr,'unit.i':run([old,'-E','-P','unit.c'],history,opts=strict).stdout})
assert read(history,'unit.i')==real

def admit(name,files,*,modes=(),loc=False,same=False):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,opts=strict).stdout
    assert pp==run([old,'-E','-P','unit.c'],d,opts=strict).stdout
    if modes:
        # This source family has no whitespace-bearing tokens.
        assert pp.split()==run([*ref,'-E','-P','unit.c'],d).stdout.split()
    write(d,{'unit.i':pp})
    run([cli,*compile_unit],d,opts=strict)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert read(d,'unit.d')==dep
    for mode in modes:
        run([*ref,f'-O{mode}',*compile_unit,'-MT','unit.o','-MF','ref.d','-o',f'gcc{mode}.o'],d)
        assert read(d,'ref.d')==dep
    blobs=objects[name]=read(d,'unit.o')
    if same:
        run([old,*compile_unit,'-o','old.o','-MT','unit.o'],d,opts=strict)
        assert read(d,'old.o')==blobs and read(d,'old.d')==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if loc:
        token,line,column=(b'__builtin_memcpy',3,46) if loc is True else loc
        row.update(locate=[pp.index(token)],locations=[dict(file='subject.h',line=line,column=column)])
    rows.append(row)

edit=real.replace(b'return ld64(p);', b'return ld64(p)^0x8000000000000000UL;')
assert len(edit)>len(real)
admit('ld64',{'unit.c':real},modes=(0,2))
admit('header',{'unit.c':quote,'subject.h':crlf(real)},modes=(2,),loc=True)
admit('edited',{'unit.c':quote,'subject.h':crlf(edit)},modes=(0,2),loc=True)
assert objects['ld64']==objects['header']!=objects['edited']
for suffix,spelling in (
    ('octal',b'010'),('hex',b'0x8'),('u32',b'8u'),('long',b'8L'),('ulong',b'8UL'),
    ('longlong',b'8LL'),('ulonglong',b'8ULL'),('decoded-character',br"'\b'"),
):
    admit('size-'+suffix,{'unit.c':real.replace(b', 8)',b', '+spelling+b')')},modes=(2,))
    assert objects['size-'+suffix]==objects['ld64']
macro=real.replace(b', 8)',b', SIZE)')
admit('macro-size',{'unit.c':b'#define SIZE 8u\n'+macro},modes=(2,))
assert objects['macro-size']==objects['ld64']
places=types+b'''
u64 copy_choose(const u8 *p,const unsigned char *q,int choose,u64 initial){
  u64 v=initial;
  if(choose==1)((__builtin_memcpy(&v,p,010u)));
  else if(choose==2)__builtin_memcpy(&v,q,0x8);
  return v;
}
u64 copy_scopes(const u8 *p,const u8 *q){
  u64 v; __builtin_memcpy(&v,p,8UL);
  u64 first;
  { u64 v; __builtin_memcpy(&v,q,8); first=v; }
  return v^first;
}
u64 copy_loop(const u8 *p,int count){
  u64 v=12UL;
  for(int i=0;i<count;i++)__builtin_memcpy(&v,p,8u);
  return v;
}
'''
admit('places',{'unit.c':places},modes=(0,2))
# These reserved-name paths are incumbent Cozaic witnesses, not portable
# GCC user programs (so no GCC compile or run using such declarations).
ordinary=types+b'''
u64 __builtin_memcpy(const u8 *p,u64 n);
u64 ordinary(const u8 *p,u64 n){return __builtin_memcpy(p,n);}
u64 local_value(void){u64 __builtin_memcpy=7UL;return __builtin_memcpy;}
int trailing(unsigned a){return __builtin_ctz(a);}
'''
admit('old-call-and-ctz',{'unit.c':ordinary},same=True)
admit('old-type-name',{'unit.c':b'typedef unsigned long __builtin_memcpy;\n'
    b'__builtin_memcpy f(void){__builtin_memcpy v=8UL;return v;}\n'},same=True)
admit('wrong-word',{'unit.c':real.replace(b'return ld64(p);',b'return ld64(p)|1UL;')},
      modes=(2,))

def elf(name):
    path=out/name/'unit.o'
    raw,sections,symbols,rels=read_et_rel(path)
    sec=next(s for s in sections if s['name']=='.text')
    text=section_bytes(raw,sec)
    ops=decode_text(path,text)
    funcs={s['name']:s for s in symbols if s['type']==2 and s['section']==sec['index']}
    body={k:[(at,text[at:at+size],op) for at,(size,op) in sorted(ops.items())
             if includes(fn,at,size)] for k,fn in funcs.items()}
    return raw,text,symbols,rels,funcs,body

raw,text,symbols,rels,funcs,bodies=elf('ld64')
assert not rels and not any(s['name']=='__builtin_memcpy' for s in symbols)
assert (funcs['ld64']['bind'],funcs['load_entry']['bind'])==(0,1)
ops={at:(b,op) for at,b,op in bodies['ld64']}
shape={0x12:'48 8b 85 f8 ff ff ff',0x19:'48 8b 00',
       0x1c:'48 89 85 f0 ff ff ff',0x23:'48 8b 85 f0 ff ff ff'}
assert all(ops[at][0]==bytes.fromhex(bs) for at,bs in shape.items())
assert ops[0x19][1]=='mov rax,QWORD PTR [rax]'
calls=[(at,b) for body in bodies.values() for at,b,_ in body if b[:1]==b'\xe8']
assert len(calls)==1 and calls[0][0]+5+int.from_bytes(calls[0][1][1:],'little',signed=True)==funcs['ld64']['value']
observed=dict(bytes=len(raw),text=len(text),sha=hash_of(raw),copyBytes=17,
              copyInstructions=3,localCallSites=len(calls),relocations=len(rels))
_,_,symbols,rels,_,_=elf('old-call-and-ctz')
assert [(symbols[info>>32]['name'],info&0xffffffff,add) for _,info,add in rels]==[
    ('__builtin_memcpy',4,-4)]

run([*ref,'-O2','-c',here/'ld64-copy-driver.c','-o','driver.o'])
expected=b'1057 defined u64 results: all bits, sixteen offsets, full extent and high-address source; named branches and scopes\n'
write(out,{'expected.stdout':expected})
def link(name,*comps,argv=(),status=0,driver='driver.o',stdout='expected.stdout'):
    exe=out/('app-'+name)
    run([linker,driver,*['/'.join(x) for x in comps],'-o',exe])
    r=run([exe,*argv],status=status)
    assert r.stdout==(b'' if status else read(out,stdout)) and not r.stderr
    if any(f=='unit.o' for _,f in comps):
        row=dict(name=name,parts=comps,args=argv,status=status)
        if driver!='driver.o':row.update(driver=driver,stdout=stdout)
        links.append(row)

for u,v in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    link(f'matrix-{u}-{v}',('ld64',u),('places',v))
link('edited',('edited','unit.o'),('places','unit.o'),argv=('edited',))
link('wrong-edit',('edited','unit.o'),('places','unit.o'),status=5)
link('wrong-word',('wrong-word','unit.o'),('places','unit.o'),status=5)
link('wrong-word-gcc',('wrong-word','gcc2.o'),('places','gcc2.o'),status=5)

def reject(name,source,line,col,reason,*,mapped=False,same=False,previous=None,archive=None):
    d=out/name
    file='subject.h' if mapped else 'unit.c'
    files={'unit.c':quote,'subject.h':crlf(source)} if mapped else {'unit.c':source}
    write(d,files)
    dep=read(out/'header','unit.d')
    write(d,{'unit.o':objects['ld64'],'unit.d':dep})
    r=run([archive or cli,*compile_unit],d,opts=strict,status=1)
    assert not r.stdout and r.stderr==f'{file}:{line}:{col}: error: {reason}\n'.encode(),(name,r.stderr)
    assert read(d,'unit.o')==objects['ld64'] and read(d,'unit.d')==dep
    if archive:
        # Retain the exact original bytes and held artifact against the
        # historical compiler; the new full gate reuses the same input.
        write(d,{'diagnostic.txt':r.stderr})
        return
    if same or previous:
        prev=run([previous or old,*compile_unit],d,opts=strict,status=1)
        assert not prev.stdout and prev.stderr
        if same:assert prev.stderr==r.stderr
        else:write(d,{'old.err':prev.stderr})
        assert read(d,'unit.o')==objects['ld64'] and read(d,'unit.d')==dep
    write(d,{'diagnostic.txt':r.stderr})
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file=file,line=line,column=col,reason=reason)))

def suite(s,d='unsigned long v;'):
    return f'unsigned long f(const unsigned char *p){{{d}{s}return v;}}\n'.encode()

effect='__builtin_memcpy(&v,p,8)'
dest='fixed byte copy requires & of a mutable unsigned long local'
src='fixed byte copy requires a const unsigned char * parameter'
size='fixed byte copy requires literal size 8'
close='expected ) after fixed byte copy arguments'
discard='fixed byte copy requires a discarded expression statement'
integer='expected an integer value'
semi='expected ; after expression'
for name,program,line,col,reason in (
    ('no-address',suite('__builtin_memcpy(v,p,8);'),1,74,dest),
    ('global-dest',b'extern unsigned g;\n'+suite('__builtin_memcpy(&g,p,8);'),2,75,dest),
    ('param-dest',b'unsigned long f(const unsigned char *p,unsigned long v){'+effect.encode()+b';return v;}\n',1,75,dest),
    ('const-dest',suite(effect+';','const unsigned long v=0UL;'),1,85,dest),
    ('signed-dest',suite(effect+';','long v;'),1,66,dest),
    ('ull-dest',suite(effect+';','unsigned long long v;'),1,80,dest),
    ('uint-dest',suite(effect+';','unsigned v;'),1,70,dest),
    ('array-dest',suite('__builtin_memcpy(&a,p,8);','unsigned long v=0UL;unsigned a[2];'),1,93,dest),
    ('pair-dest',b'struct Q { int a; int b; };\n'+suite('__builtin_memcpy(&a,p,8);','unsigned long v=0UL;struct Q a;'),2,90,dest),
    ('grouped-dest',suite('__builtin_memcpy(&(v),p,8);'),1,75,dest),
    ('computed-dest',suite('__builtin_memcpy(&v+1,p,8);'),1,76,'expected , after fixed byte copy destination'),
    ('char-src',suite(effect+';').replace(b'const unsigned char *p',b'const char *p'),1,68,src),
    ('integer-src',suite(effect+';').replace(b'const unsigned char *p',b'unsigned long p'),1,70,src),
    ('shadowed-src',suite('{unsigned long p=0UL;'+effect+';}'),1,98,src),
    ('grouped-src',suite('__builtin_memcpy(&v,(p),8);'),1,77,src),
    ('computed-src',suite('__builtin_memcpy(&v,p+0,8);'),1,78,'expected , after fixed byte copy source'),
    ('null-source',suite('__builtin_memcpy(&v,0,8);'),1,77,src),
    ('array-src',suite('__builtin_memcpy(&v,a,8);','unsigned long v=0UL;unsigned a[2];'),1,95,src),
    ('wrong-small',suite('__builtin_memcpy(&v,p,7);'),1,79,size),
    ('low-8-long',suite('__builtin_memcpy(&v,p,0x100000008UL);'),1,79,size),
    ('low-8-longlong',suite('__builtin_memcpy(&v,p,0x100000008ULL);'),1,79,size),
    ('enum-size',b'enum { Count=8 };\n'+suite('__builtin_memcpy(&v,p,Count);'),2,79,size),
    ('variable-size',suite('__builtin_memcpy(&v,p,n);','unsigned long v;unsigned n=8;'),1,92,size),
    ('computed-size',suite('__builtin_memcpy(&v,p,8+0);'),1,80,close),
    ('parenthesized-size',suite('__builtin_memcpy(&v,p,(8));'),1,79,size),
    ('extra-arg',suite('__builtin_memcpy(&v,p,8,0);'),1,80,close),
    ('no-close',suite('__builtin_memcpy(&v,p,8;'),1,80,close),
    ('no-semi',suite(effect),1,81,semi),
    ('missing-after-group',suite('('+effect+')'),1,83,semi),
    ('return',b'unsigned long f(const unsigned char *p){unsigned long v;return '+effect.encode()+b';}\n',1,88,integer),
    ('assignment',suite('v='+effect+';'),1,83,integer),
    ('initializer',suite('', 'unsigned long v='+effect+';'),1,81,integer),
    ('unary-plus',suite('+'+effect+';'),1,82,integer),
    ('branch',suite('if('+effect+')return 0UL;'),1,84,integer),
    ('binary',suite(effect+'+0;'),1,83,integer),
    ('member',suite(effect+'.x;'),1,82,'member access requires a pair'),
    ('conditional',suite('1?'+effect+':0;'),1,85,integer),
    ('cast',suite('(unsigned long)'+effect+';'),1,57,'64-bit integer casts are outside scalar transport'),
    ('ptr-argument',b'void sink(const unsigned char *);\n'+suite('sink('+effect+');'),2,86,'expected matching const unsigned char * argument'),
    ('word-argument',b'void sink(unsigned long);\n'+suite('sink('+effect+');'),2,86,integer),
    ('for-init',suite('for('+effect+';0;){}'),1,61,discard),
    ('for-update',suite('for(;0;'+effect+'){}'),1,64,discard),
    ('for-cond',suite('for(;'+effect+';){}'),1,86,integer),
):
    reject(name,program,line,col,reason)

bad=real.replace(b', 8)',b', 7)')
reject('header-invalid',bad,3,70,size,mapped=True)
for name,program,line,col,reason in (
    ('address-still-closed',suite('&v;'),1,57,'unsupported or missing expression'),
    ('lex-sticky',suite(effect+';')+b'_Atomic int bad;\n',2,1,'C keyword outside the implemented grammar'),
    ('pp-sticky',suite(effect+';')+b'#error old\n',2,2,'unsupported preprocessing directive'),
    ('local-shadow',b'unsigned long f(void){unsigned long __builtin_memcpy=7UL;return __builtin_memcpy(1UL);}\n',
     1,65,'a local scalar cannot be called'),
    ('late-private',b'unsigned long f(void){return __builtin_memcpy(1UL);}\nstatic unsigned long __builtin_memcpy(unsigned long n){return n;}\n',
     1,30,'static inline function is not yet visible'),
    ('data-name',b'extern int __builtin_memcpy;\nint f(void){return __builtin_memcpy(1);}\n',2,20,'unknown function'),
    ('typedef-name',b'typedef unsigned long __builtin_memcpy;\n__builtin_memcpy f(void){return __builtin_memcpy(1UL);}\n',2,33,'unknown function'),
    ('enum-name',b'enum { __builtin_memcpy=9 };\nint f(void){return __builtin_memcpy(1);}\n',2,20,'unknown function'),
    ('ordinary-memcpy',b'int f(void){ return memcpy(1); }\n',1,21,'unknown function'),
    ('old-ctz',b'int f(void){return __builtin_ctz();}\n',1,20,'__builtin_ctz requires exactly one argument'),
):
    reject(name,program,line,col,reason,same=True)

def make_rebuild(stock,revision,peer,first,changed,driver,stdout):
    with tempfile.TemporaryDirectory(prefix='cozaic-ld64-make-') as temp:
        d=Path(temp)
        write(d,{'unit.c':quote,'subject.h':crlf(stock),'places.c':peer,'driver.o':read(out,driver)})
        (d/'Makefile').write_text('''app: unit.o places.o driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d places.d
''')
        for f in d.iterdir():os.utime(f,(1700000000,1700000000))
        cmd=[make,'-rR','--no-print-directory','app',f'COZAIC={cli}',f'LINKER={linker}']
        run(cmd,d)
        assert run(['./app'],d).stdout==read(out,stdout) and read(d,'unit.o')==objects[first]
        for ep,edited in ((1700000001,True),(1700000003,False)):
            products=('app','unit.o','places.o','driver.o')
            for name in products:os.utime(d/name,(ep,ep))
            run([*cmd,'-q'],d)
            write(d,{'subject.h':crlf(revision if edited else stock)})
            os.utime(d/'subject.h',(ep+1,ep+1))
            run([*cmd,'-q'],d,status=1)
            run(cmd,d)
            run([*cmd,'-q'],d)
            assert run(['./app',*(['edited'] if edited else [])],d).stdout==read(out,stdout)
            assert {n for n in products if (d/n).stat().st_mtime_ns!=ep*10**9}=={'app','unit.o'}
            assert read(d,'unit.o')==objects[changed if edited else first]
            assert read(d,'unit.d')==b'unit.o: unit.c subject.h\n'

make_rebuild(real,edit,places,'header','edited','driver.o','expected.stdout')

record=dict(fixtures=len(rows),rejects=sum('error' in row for row in rows),
            originalBytes=len(real),originalSHA=hash_of(real),original=observed,
            definedResults=1057,offsets=16,libcCopyCalls=0,workerLinks=len(links),
            linkMatrix=9,pureGcc=4,sameCodeSizeSpellings=9,definedWrongSources=2,
            conditionalAndScope=True,selectiveMake=True)

def word_gate(previous):
    start_rows,start_links=len(rows),len(links)
    real32=word[11]+word[13]+word[16]+b'u32 load32_entry(const u8 *p) { return ld32(p); }\n'
    assert len(real32)==187 and hash_of(real32)=='0f2429f15bb8788e78188dff465e8bdadf4c1455657dbb81a192c76bd593e386'
    old_dst='fixed byte copy requires & of a mutable unsigned long local'
    history32=out/'predecessor32'
    write(history32,{'unit.c':real32})
    before=run([previous,*compile_unit],history32,opts=strict,status=1)
    assert not before.stdout and before.stderr==f'unit.c:3:64: error: {old_dst}\n'.encode()
    assert not (history32/'unit.o').exists() and not (history32/'unit.d').exists()
    old_pp=run([previous,'-E','-P','unit.c'],history32,opts=strict).stdout
    assert old_pp==real32
    write(history32,{'old.err':before.stderr,'unit.i':old_pp})
    edit32=real32.replace(b'return ld32(p);',b'return ld32(p)^0x80000000u;')
    admit('ld32',{'unit.c':real32},modes=(0,2))
    admit('header32',{'unit.c':quote,'subject.h':crlf(real32)},modes=(2,),loc=True)
    admit('edited32',{'unit.c':quote,'subject.h':crlf(edit32)},modes=(2,),loc=True)
    assert objects['ld32']==objects['header32']!=objects['edited32']
    for name,form in [('octal',b'04'),('hex',b'0x4'),('ulong',b'4UL'),
                      ('ulonglong',b'4ULL'),('character',br"'\4'")]:
        admit('size32-'+name,{'unit.c':real32.replace(b', 4)',b', '+form+b')')},modes=(2,))
        assert objects['size32-'+name]==objects['ld32']
    places32=word[9]+word[11]+word[13]+b'''
u64 copy_both_widths(const u8 *p,const unsigned char *q){
    u64 whole;
    u32 neighbor=0xdecafbadu;
    u32 bits;
    __builtin_memcpy(&whole,q,8UL);
    (__builtin_memcpy(&bits,p,4u));
    return whole^bits^neighbor;
}
'''
    admit('word-places',{'unit.c':places32},modes=(0,2))
    assert objects['ld64']==(out/'ld64'/'unit.o').read_bytes()
    prev64=out/'previous64'
    write(prev64,{'unit.c':real})
    run([previous,*compile_unit],prev64,opts=strict)
    assert read(prev64,'unit.o')==objects['ld64'] and read(prev64,'unit.d')==b'unit.o: unit.c\n'

    raw32,text32,syms32,rels32,fn32,body32=elf('ld32')
    assert not rels32 and not any(s['name']=='__builtin_memcpy' for s in syms32)
    assert (fn32['ld32']['bind'],fn32['load32_entry']['bind'])==(0,1)
    at32={at:(b,op) for at,b,op in body32['ld32']}
    shape32={0x12:'48 8b 85 f8 ff ff ff',0x19:'8b 00',
             0x1b:'89 85 f4 ff ff ff',0x21:'8b 85 f4 ff ff ff'}
    assert all(at32[at][0]==bytes.fromhex(bs) for at,bs in shape32.items())
    assert at32[0x19][1]=='mov eax,DWORD PTR [rax]'
    loc32=[(at,b) for body in body32.values() for at,b,_ in body if b[:1]==b'\xe8']
    assert len(loc32)==1 and loc32[0][0]+5+int.from_bytes(loc32[0][1][1:],'little',signed=True)==fn32['ld32']['value']
    obs32=dict(bytes=len(raw32),text=len(text32),sha=hash_of(raw32),copyBytes=15,
               copyInstructions=3,localCallSites=1,relocations=0)
    _,_,_,relm,_,bodym=elf('word-places')
    assert not relm
    enc=[b.hex() for _,b,_ in bodym['copy_both_widths']]
    def chain(items):
        return any(enc[i:i+len(items)]==items for i in range(len(enc)-len(items)+1))
    assert chain(['488b85f0ffffff','488b00','488985e8ffffff'])
    assert chain(['488b85f8ffffff','8b00','8985e0ffffff'])
    assert '8985e4ffffff' in enc   # Neighbor slot at destination offset + 4.
    assert '8b85e4ffffff' in enc  # It is later observed, not a dead spill.

    argv=dict(driver='word-driver.o',stdout='word-expected.stdout')
    run([*ref,'-O2','-c',here/'ld32-copy-driver.c','-o',argv['driver']])
    write(out,{argv['stdout']:b'545 defined u32 results: all bits, sixteen offsets, four-byte extent; u64 and adjacent local unchanged\n'})
    for a,b in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
        composed='unit.o' if 'unit.o' in (a,b) else 'gcc2.o'
        link(f'word-matrix-{a}-{b}',('ld32',a),('ld64',b),('word-places',composed),**argv)
    link('word-edited',('edited32','unit.o'),('ld64','unit.o'),('word-places','unit.o'),
         argv=('edited',),**argv)
    link('word-wrong-edit',('edited32','unit.o'),('ld64','unit.o'),('word-places','unit.o'),
         status=5,**argv)

    def dword_arg(to):
        return real32.replace(b'&v, p, 4)',to)
    for key,program,line,col,reason,mapped in (
        ('word-uint-eight',dword_arg(b'&v, p, 8)'),3,64,old_dst,True),
        ('word-ulong-four',real.replace(b', 8)',b', 4)'),3,70,size,False),
        ('word-uint-lexprefix',dword_arg(b'&v, p, 0x100000004UL)'),3,64,old_dst,False),
        ('word-uint-missing-close',dword_arg(b'&v, p, 4'),3,64,old_dst,False),
        ('word-uint-wrong-source',dword_arg(b'&v, 0, 4)'),3,64,old_dst,False),
        ('word-uint-bad-comma',dword_arg(b'&v p, 4)'),3,64,old_dst,False),
        ('word-signed-local',real32.replace(b'u32 v;',b'int v;'),3,64,old_dst,False),
        ('word-readonly-local',real32.replace(b'u32 v;',b'const u32 v=0u;'),3,73,old_dst,False),
        ('word-uint-nonnumeric-size',b'enum { Count=4 };\n'+dword_arg(b'&v, p, Count)'),4,64,old_dst,False),
        ('word-ulong-source-first',real.replace(b'&v, p, 8)',b'&v, 0, 4)'),3,67,src,False),
    ):
        reject(key,program,line,col,reason,mapped=mapped,same=True,previous=previous)
    for key,program,newcol,reason,oldcol in (
        ('word-uint-missing-semi',real32.replace(b'4); return v',b'4) return v'),73,semi,64),
        ('word-uint-assigned',real32.replace(b'; __builtin_memcpy',b'; v=__builtin_memcpy'),74,integer,66),
        ('word-uint-for-clause',real32.replace(b'; __builtin_memcpy(&v, p, 4);',
                    b'; for(__builtin_memcpy(&v, p, 4);0;){}'),50,discard,68),
    ):
        reject(key,program,3,newcol,reason,previous=previous)
        assert read(out/key,'old.err')==f'unit.c:3:{oldcol}: error: {old_dst}\n'.encode()
    # Entire unchanged old copy body is just a dependency-independent peer here.
    make_rebuild(real32,edit32,places32+real[len(types):],'header32','edited32',
                 argv['driver'],argv['stdout'])
    return dict(fixtures=len(rows)-start_rows,rejects=sum('error' in r for r in rows[start_rows:]),
                original=obs32,originalBytes=len(real32),definedResults=545,offsets=16,
                workerLinks=len(links)-start_links,matrix=9,pureGcc=4,adjacentLocal=True,
                oldLd64Artifact=True,selectiveMake=True,oldPrefixRejections=10,contextArchives=3)

if a.ld32_baseline:
    record['word']=word_gate(a.ld32_baseline.resolve())


def store_gate(previous):
    start_rows,start_links=len(rows),len(links)
    store64=types+word[18]+b'void store_entry(u8 *p, u64 v) { st64(p,v); }\n'
    store32=word[11]+word[13]+word[19]+b'void store32_entry(u8 *p, u32 v) { st32(p,v); }\n'
    assert (len(store64),hash_of(store64))==(169,'0227abf07fe4012b980a3487963c839c2cec5763acf9ab22f9c06496cae8cc24')
    assert (len(store32),hash_of(store32))==(170,'26bfd2e54875f1b26d0b6f84617d9bae605f2e9b722d57e9863ac324068dddbc')
    narrow='narrow integer types are supported only in scalar typedef declarations'
    for label,program in (('64',store64),('32',store32)):
        history=out/('pre-store'+label)
        write(history,{'unit.c':program})
        r=run([previous,*compile_unit],history,opts=strict,status=1)
        assert r.stderr==f'unit.c:3:25: error: {narrow}\n'.encode() and not r.stdout
        assert not list(history.glob('unit.[od]'))
        pp=run([previous,'-E','-P','unit.c'],history,opts=strict).stdout
        assert pp==program
        write(history,{'old.err':r.stderr,'unit.i':pp})
    admit('store64',{'unit.c':store64},modes=(0,2))
    admit('store32',{'unit.c':store32},modes=(0,2))
    admit('store-raw',{'unit.c':store64.replace(b'u8 *',b'unsigned char *')},modes=(2,))
    admit('store-alias',{'unit.c':store64.replace(b'static inline void st64',
          b'typedef u8 Leaf;\nstatic inline void st64').replace(b'u8 *',b'Leaf *')},modes=(2,))
    revised=store64.replace(b'{ __builtin_memcpy(p, &v, 8); }',
              b'{ v^=0x8000000000000000UL; __builtin_memcpy(p, &v, 8); }')
    assert revised!=store64
    param_location=(b'u8 *p',3,25)
    admit('store-header',{'unit.c':quote,'subject.h':crlf(store64)},modes=(2,),loc=param_location)
    admit('store-edited',{'unit.c':quote,'subject.h':crlf(revised)},modes=(2,),loc=param_location)
    assert objects['store64']==objects['store-raw']==objects['store-alias']==objects['store-header']
    assert objects['store-edited']!=objects['store64']
    places=types+word[11]+b'''
void store_order(u8 *p,unsigned char *q,u64 v,u32 w){
    v^=0x0102030405060708UL;
    __builtin_memcpy(p,&v,8UL);
    (__builtin_memcpy(q,&w,04u));
}
void store_stack(unsigned a,unsigned b,unsigned c,unsigned d,unsigned e,unsigned f,u8 *p,u64 v){
    if(a+b+c+d+e+f==21u)__builtin_memcpy(p,&v,010);
}
void observe_mutable(unsigned char *,u64);
void forward_mutable(u8 *p,u64 tag){observe_mutable((p),tag);}
'''
    admit('store-places',{'unit.c':places},modes=(0,2))

    shapes={}
    for name,inner,outer,label,atvals,op,nbytes in (
        ('store64','st64','store_entry','qword',
         {0x19:'48 8b 85 f0 ff ff ff',0x20:'48 8b 95 f8 ff ff ff',0x27:'48 89 02'},
         'mov QWORD PTR [rdx],rax',17),
        ('store32','st32','store32_entry','dword',
         {0x18:'8b 85 f4 ff ff ff',0x1e:'48 8b 95 f8 ff ff ff',0x25:'89 02'},
         'mov DWORD PTR [rdx],eax',15),
    ):
        raw,text,syms,rs,fn,body=elf(name)
        assert not rs and not any(s['name']=='__builtin_memcpy' for s in syms)
        assert (fn[inner]['bind'],fn[outer]['bind'])==(0,1)
        got={at:(b,asm) for at,b,asm in body[inner]}
        assert all(got[at][0]==bytes.fromhex(v) for at,v in atvals.items())
        assert got[max(atvals)][1]==op
        local=[(at,b) for part in body.values() for at,b,_ in part if b[:1]==b'\xe8']
        assert len(local)==1 and local[0][0]+5+int.from_bytes(local[0][1][1:],'little',signed=True)==fn[inner]['value']
        shapes[label]=dict(bytes=len(raw),text=len(text),sha=hash_of(raw),instructions=3,storeBytes=nbytes,
                           localCalls=1,relocations=0)
    _,_,sym,rel,_,body=elf('store-places')
    assert [(sym[info>>32]['name'],info&0xffffffff,add) for _,info,add in rel]==[
        ('observe_mutable',4,-4)]
    stack_encoding={b.hex() for _,b,_ in body['store_stack']}
    # Slot 7 and slot 8 reads, then typed private home and caller store.
    assert {'488b8510000000','488b8518000000','488b85d8ffffff','488b95e0ffffff','488902'}<=stack_encoding

    driver='store-driver.o'
    stdout='store-expected.stdout'
    flags=dict(driver=driver,stdout=stdout)
    run([*ref,'-O2','-c',here/'fixed-store-driver.c','-o',driver])
    write(out,{stdout:b'1057 eight-byte and 545 four-byte stores; sentinels, caller alias, overlap, slots and forwarding OK\n'})
    for a,b in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
        composition='unit.o' if 'unit.o' in (a,b) else 'gcc2.o'
        link(f'store-{a}-{b}',('store64',a),('store32',b),('store-places',composition),**flags)
    link('store-edited',('store-edited','unit.o'),('store32','unit.o'),('store-places','unit.o'),
          argv=('edited',),**flags)
    link('store-wrong-edit',('store-edited','unit.o'),('store32','unit.o'),('store-places','unit.o'),
          status=5,**flags)

    make_rebuild(store64,revised,places+store32[len(word[11]+word[13]):],
                 'store-header','store-edited',driver,stdout)

    def func(s):
        return f'void f(unsigned char *p,unsigned long v){{{s}}}\n'.encode()
    effect='__builtin_memcpy(p,&v,8)'
    role='fixed byte store requires & of an unsigned scalar parameter'
    old_dst='fixed byte copy requires & of a mutable unsigned long local'
    pointer='expected matching unsigned char * argument'
    old_source='fixed byte copy requires a const unsigned char * parameter'
    expr='unsupported or missing expression'
    unchanged=(
        ('no-star',b'void f(unsigned char p);\n',1,8,narrow),
        ('double-star',b'void f(unsigned char **p);\n',1,8,narrow),
        ('array',b'void f(unsigned char *p[2]);\n',1,8,narrow),
        ('pointer-qualifier',b'void f(unsigned char *const p);\n',1,8,narrow),
        ('wrong-alias',b'typedef signed char u8;\nvoid f(u8 *p);\n',2,8,narrow),
        ('late-alias',b'void f(u8 *p);\ntypedef unsigned char u8;\n',1,8,'expected int, unsigned int, or declared type name'),
        ('global',b'extern unsigned char *p;\n',1,8,narrow),
        ('local',b'void f(void){unsigned char *p;}\n',1,14,narrow),
        ('pointer-typedef',b'typedef unsigned char *P;\n',1,23,'expected scalar typedef name'),
        ('const-destination',func(effect+';').replace(b'unsigned char *',b'const unsigned char *'),1,65,old_dst),
        ('integer-destination',b'void f(unsigned long p,unsigned long v){'+effect.encode()+b';}\n',1,58,old_dst),
        ('pp-first',func(effect+';')+b'#error sentinel\n',2,2,'unsupported preprocessing directive'),
        ('lex-first',func(effect+';')+b'_Atomic int bad;\n',2,1,'C keyword outside the implemented grammar'),
    )
    for name,source,line,col,reason in unchanged:
        reject('store-'+name,source,line,col,reason,same=True,previous=previous)
    reject('store-pointer-return',b'unsigned char *f(void);\n',1,1,narrow,archive=previous)

    refused=(
        ('main',b'int main(unsigned char *p){return 0;}\n',1,10,'unsigned char * parameters are outside the main entry-point subset'),
        ('const-to-mutable',b'void g(unsigned char *);\nvoid f(const unsigned char *p){g(p);}\n',2,35,pointer),
        ('mutable-to-const',b'void g(const unsigned char *);\nvoid f(unsigned char *p){g(p);}\n',2,29,'expected matching const unsigned char * argument'),
        ('const-prototype',b'void g(unsigned char *);\nvoid g(const unsigned char *);\n',2,6,'conflicting parameter type'),
        ('late-callee',b'void f(unsigned char *p){g(p);}\nvoid g(unsigned char *p){}\n',1,26,'pointer forwarding requires a visible function declaration'),
        ('null-literal',b'void g(unsigned char *);\nvoid f(void){g(0);}\n',2,17,pointer),
        ('integer-argument',b'void g(unsigned char *);\nvoid f(unsigned long p){g(p);}\n',2,28,pointer),
        ('write-index',func('p[0u]=1;'),1,43,'unsigned char * values may only be forwarded or used in fixed stores'),
        ('read-index',b'int f(unsigned char *p){return p[0u];}\n',1,33,integer),
        ('deref',func('*p=1;'),1,42,expr),
        ('assign-ptr',func('p=0;'),1,45,'assignment needs a writable lvalue'),
        ('pointer-add',func('p+1;'),1,45,integer),
        ('pointer-truth',func('if(p)return;'),1,46,integer),
        ('pointer-cast',func('(unsigned long)p;'),1,42,'64-bit integer casts are outside scalar transport'),
        ('take-address',func('&p;'),1,42,expr),
        ('used-as-load',b'unsigned long f(unsigned char *p){unsigned long v;__builtin_memcpy(&v,p,8);return v;}\n',1,71,old_source),
        ('destination-shadow',func('{unsigned long p=0UL;'+effect+';}'),1,80,old_dst),
        ('source-shadow',func('{unsigned long v=0UL;'+effect+';}'),1,83,role),
        ('source-local',b'void f(unsigned char *p){unsigned long v=0UL;'+effect.encode()+b';}\n',1,66,role),
        ('source-signed',func(effect+';').replace(b'unsigned long v',b'long v'),1,53,role),
        ('source-other-rank',func(effect+';').replace(b'unsigned long v',b'unsigned long long v'),1,67,role),
        ('source-no-address',func('__builtin_memcpy(p,v,8);'),1,61,role),
        ('address-destination',func('__builtin_memcpy(&p,&v,8);'),1,60,old_dst),
        ('computed-destination',func('__builtin_memcpy(p+1,&v,8);'),1,60,'expected , after fixed byte copy destination'),
        ('computed-source',func('__builtin_memcpy(p,&v+1,8);'),1,63,'expected , after fixed byte copy source'),
        ('grouped-source',func('__builtin_memcpy(p,&(v),8);'),1,62,role),
        ('width64-4',func('__builtin_memcpy(p,&v,4);'),1,64,size),
        ('width32-8',func(effect+';').replace(b'unsigned long v',b'unsigned v'),1,59,'fixed byte copy requires literal size 4'),
        ('wide-extent',func('__builtin_memcpy(p,&v,0x100000008UL);'),1,64,size),
        ('dynamic-extent',func('unsigned n=8u;__builtin_memcpy(p,&v,n);'),1,78,size),
        ('enum-extent',b'enum { Count=8 };\n'+func('__builtin_memcpy(p,&v,Count);'),2,64,size),
        ('missing-close',func('__builtin_memcpy(p,&v,8;'),1,65,close),
        ('missing-semicolon',func(effect),1,66,semi),
        ('for-clause',func('for('+effect+';0;){}'),1,46,discard),
        ('for-update',func('for(;0;'+effect+'){}'),1,49,discard),
        ('branch',func('if('+effect+')return;'),1,69,integer),
        ('value',func('v='+effect+';'),1,68,integer),
        ('return-value',b'unsigned long f(unsigned char *p,unsigned long v){return '+effect.encode()+b';}\n',1,82,integer),
        ('pointer-result',b'void g(unsigned char *);\n'+func('g('+effect+');'),2,68,pointer),
        ('outer-group-missing-semi',func('('+effect+')'),1,68,semi),
    )
    for name,source,line,col,reason in refused:
        reject('store-'+name,source,line,col,reason,previous=previous)

    wrong_header=store64.replace(b', 8)',b', 4)')
    col=wrong_header.splitlines()[2].index(b', 4)')+3
    reject('store-invalid-header',wrong_header,3,col,size,mapped=True,previous=previous)
    return dict(fixtures=len(rows)-start_rows,rejects=len(unchanged)+len(refused)+1,
                workerLinks=len(links)-start_links,original64SHA=hash_of(store64),original32SHA=hash_of(store32),
                shapes=shapes,defined64=1057,defined32=545,offsets=16,matrix=9,pureGcc=4,
                unchangedRejections=len(unchanged),nominalAndScope=True,overlapAndAdjacency=True,
                stackAndForward=True,selectiveMake=True)

if a.store_baseline:
    record['store']=store_gate(a.store_baseline.resolve())


def half_gate(previous):
    # Bind all four source lines to the header; wrappers only expose
    # the actual static payload for typed independent linking.
    start_rows,start_links=len(rows),len(links)
    types16=word[12]+word[13]
    real16=types16+word[17]+word[20]+b'''u16 load16_entry(const u8 *p) { return ld16(p); }
void store16_entry(u8 *p, u16 v) { st16(p,v); }
'''
    assert (len(real16),hash_of(real16))==(307,'a44db886409551e97633c06738e2acc3e555189a4928db8fe65ac948a7acba59')
    history=out/'pre-half'
    write(history,{'unit.c':real16})
    narrow='narrow integer types are supported only in scalar typedef declarations'
    old_failure=f'unit.c:3:15: error: {narrow}\n'.encode()
    r=run([previous,*compile_unit],history,opts=strict,status=1)
    assert not r.stdout and r.stderr==old_failure and not list(history.glob('unit.[od]'))
    assert run([previous,'-E','-P','unit.c'],history,opts=strict).stdout==real16
    held=objects['ld64']
    dep=read(out/'header','unit.d')
    write(history,{'unit.o':held,'unit.d':dep,'old.err':r.stderr,'unit.i':real16})
    r=run([previous,*compile_unit],history,opts=strict,status=1)
    assert r.stderr==old_failure and read(history,'unit.o')==held and read(history,'unit.d')==dep

    admit('half-original',{'unit.c':real16},modes=(0,2))
    body16=real16[len(types16):]
    raw16=types16+body16.replace(b'u16 ',b'unsigned short int ')
    alias16=types16+b'typedef u16 Narrow;\n'+body16.replace(b'u16 ',b'Narrow ')
    admit('half-raw',{'unit.c':raw16},modes=(2,))
    admit('half-alias',{'unit.c':alias16},modes=(2,))
    loc=(b'u16 ld16',3,15)
    admit('half-header',{'unit.c':quote,'subject.h':crlf(real16)},modes=(2,),loc=loc)
    # Keep the edit within Cozaic's current grammar. It makes the
    # copy unreachable with a constant condition, without evaluating
    # or converting a narrow operand.
    revised=real16.replace(b'{ st16(p,v); }',b'{ if(0)st16(p,v); }')
    assert revised!=real16
    admit('half-edited',{'unit.c':quote,'subject.h':crlf(revised)},modes=(2,),loc=loc)
    key_bytes=objects['half-original']
    assert all(objects['half-'+n]==key_bytes for n in ('raw','alias','header'))
    assert objects['half-edited']!=key_bytes
    for label,lit in (('octal',b'02'),('hex',b'0x2'),('unsigned',b'2u'),
                      ('wide',b'2ULL'),('character',br"'\2'")):
        program=real16.replace(b', 2)',b', '+lit+b')')
        assert program!=real16
        admit('half-size-'+label,{'unit.c':program},modes=(2,))
        assert objects['half-size-'+label]==key_bytes

    bridge=types16+word[9]+word[11]+b'''
u16 load16_entry(const u8 *p);
void store16_entry(u8 *p, u16 v);
u16 peer16(u16 value);
unsigned short peer16(unsigned short value);
void peer_effect16(u16 value);
void peer_reg16(u64,u32,u16,u16,u16,u16);
void peer_stack16(u64,u32,u64,u32,u64,u32,u16,u16);
u16 reg16(u64 a, u32 b, u16 c, u16 d, u16 e, u16 f) {
    peer_reg16(a,b,c,d,e,f);
    peer_effect16(e);
    return peer16((f));
}
u16 stack16(u64 a, u32 b, u64 c, u32 d, u64 e, u32 f,
            u16 g, u16 h, const u8 *p, u8 *q) {
    peer_stack16(a,b,c,d,e,f,g,h);
    peer_effect16(g);
    store16_entry(q, peer16(h));
    return peer16(load16_entry(p));
}
u16 locals16(const u8 *p, const u8 *q, u8 *r) {
    u16 a, b;
    u32 guard = 0x690183b2u;
    u16 c;
    u64 wide = 0x89abcdef12345678UL;
    __builtin_memcpy(&a,p,2);
    __builtin_memcpy(&b,q,2);
    __builtin_memcpy(&c,q,2);
    if (wide == 0x89abcdef12345678UL && guard == 0x690183b2u) {
        peer_effect16(a);
        store16_entry(r,b);
        return c;
    }
    return peer16(a);
}
'''
    admit('half-bridge',{'unit.c':bridge},modes=(0,2))
    raw,text,syms,rs,fn,body=elf('half-original')
    assert not rs and not any(s['name']=='__builtin_memcpy' for s in syms)
    assert {k:fn[k]['bind'] for k in fn}==dict(ld16=0,st16=0,load16_entry=1,store16_entry=1)
    ordered=[s['name'] for s in syms]
    assert max(ordered.index(k) for k in ('ld16','st16'))<min(ordered.index(k) for k in ('load16_entry','store16_entry'))
    shape={
        'ld16':{0x12:'48 8b 85 f8 ff ff ff',0x19:'0f b7 00',
                0x1c:'66 89 85 f6 ff ff ff',0x23:'0f b7 85 f6 ff ff ff'},
        'st16':{0x40:'66 89 b5 f6 ff ff ff',0x47:'0f b7 85 f6 ff ff ff',
                0x4e:'48 8b 95 f8 ff ff ff',0x55:'66 89 02'},
    }
    for f,atvals in shape.items():
        at={i:(b,op) for i,b,op in body[f]}
        assert all(at[i][0]==bytes.fromhex(bs) for i,bs in atvals.items())
    for outer,inner in (('load16_entry','ld16'),('store16_entry','st16')):
        (at,b),=[(at,b) for at,b,_ in body[outer] if len(b)==5 and b[0]==0xe8]
        assert at+5+int.from_bytes(b[1:],'little',signed=True)==fn[inner]['value']
    _,_,syms,rs,_,code=elf('half-bridge')
    assert '__builtin_memcpy' not in [s['name'] for s in syms]
    assert [(syms[info>>32]['name'],info&0xffffffff,add) for _,info,add in rs].count(('peer_stack16',4,-4))==1
    encoded=lambda f:[b.hex() for _,b,_ in code[f]]
    assert {'668995f2ffffff','66898df0ffffff','66448985eeffffff','6644898decffffff'}<=set(encoded('reg16'))
    stack=encoded('stack16')
    assert {'0fb78510000000','0fb78518000000','668985d2ffffff','668985d0ffffff',
            '4889442438','4889442430'}<=set(stack)
    local=set(encoded('locals16'))
    assert {'668985e6ffffff','668985e4ffffff','8985e0ffffff',
            '668985deffffff','488985d0ffffff'}<=local

    driver='half-driver.o'
    stdout='half-expected.stdout'
    flags=dict(driver=driver,stdout=stdout)
    run([*ref,'-O2','-c',here/'fixed-half-driver.c','-o',driver])
    write(out,{stdout:b'65536 exact-value round trips, 288 offset pairs, 256 typed register/stack/frame/effect tuples; adjacent bytes, overlap and by-value alias OK\n'})
    for a,b in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
        link(f'half-{a}-{b}',('half-original',a),('half-bridge',b),**flags)
    link('half-edited',('half-edited','unit.o'),('half-bridge','unit.o'),
         argv=('edited',),**flags)
    link('half-edit-detected',('half-edited','unit.o'),('half-bridge','unit.o'),status=2,**flags)
    wrong_store=real16.replace(b'__builtin_memcpy(p, &v, 2)',b'__builtin_memcpy(p, &v, 1)')
    write(out/'half-defined-short-store',{'unit.c':wrong_store})
    run([*ref,'-O2','-c','unit.c','-o','gcc2.o'],out/'half-defined-short-store')
    link('half-defined-short-store',('half-defined-short-store','gcc2.o'),
         ('half-bridge','unit.o'),status=2,**flags)

    make_rebuild(real16,revised,bridge,'half-header','half-edited',driver,stdout)
    fit=b'int frame(void){int a[2048],b[2048],c[2048],d[2047];unsigned short x,y;return 7;}\n'
    admit('half-frame-fit',{'unit.c':fit})
    _,_,_,_,_,fit_decoded=elf('half-frame-fit')
    assert '4881ec00800000' in [b.hex() for _,b,_ in fit_decoded['frame']]

    def refused(name,marked,why,*,same=False,mapped=False):
        before,after=marked.split(b'@')
        line=before.count(b'\n')+1
        col=len(before)-before.rfind(b'\n')
        reject('half-'+name,before+after,line,col,why,mapped=mapped,same=same,previous=previous)

    match='expected matching unsigned short value'
    visible='unsigned short transport requires a visible function declaration'
    unused='unsigned short values require an exact argument or return context'
    syntax=[
        ('signed-result',b'@short f(void){return 0;}\n',narrow),
        ('signed-parameter',b'int f(@signed short n){return n;}\n',narrow),
        ('byte-parameter',b'int f(@unsigned char n){return n;}\n',narrow),
        ('byte-local',b'int f(void){@unsigned char n;return 0;}\n',narrow),
        ('byte-result',b'@unsigned char f(void){return 0;}\n',narrow),
        ('not-a-pointer',b'int f(@unsigned short *n);\n',narrow),
        ('not-an-array-param',b'int f(@unsigned short n[4]);\n',narrow),
        ('not-a-global',b'@unsigned short g;\n',narrow),
        ('not-a-field',b'struct S {@unsigned short a,b;};int f(void){return 0;}\n',narrow),
        ('not-a-cast',b'int f(void){return (@unsigned short)1;}\n',narrow),
        ('not-readonly',b'int f(void){const @unsigned short v=1;return 0;}\n',narrow),
        ('not-qualified-result',b'const @unsigned short f(void);\n',narrow),
        ('not-a-narrow-pointer-result',b'@unsigned short *f(void);\n',narrow),
        ('not-main-result',b'@unsigned short main(void){return 0;}\n',narrow),
        ('not-main-arg',b'int main(@unsigned short v){return 0;}\n',narrow),
        ('not-a-local-array',b'int f(void){@unsigned short a[2];return 0;}\n',narrow),
        ('not-a-local-init',b'int f(void){@unsigned short a=1;return 0;}\n',narrow),
        ('not-comma-init',b'int f(void){@unsigned short a,b=1;return 0;}\n',narrow),
        ('not-for-decl',b'int f(void){for(@unsigned short n;0;){}return 0;}\n',narrow),
        ('unsupported-qualifier',b'int f(@const unsigned short v){return 7;}\n',
           'const-qualified automatic/parameter types outside subset'),
        ('later-typedef',b'@U f(U v){return v;}\ntypedef unsigned short U;\n',
           'expected int, unsigned int, or declared type name'),
    ]
    for key,marked,why in syntax:refused(key,marked,why,same=True)

    def read_case(s):
        return b'unsigned short f(const unsigned char *p){unsigned short v;'+s+b'return v;}\n'
    def write_case(s):
        return b'void f(unsigned char *p,unsigned short v){'+s+b'}\n'
    size2='fixed byte copy requires literal size 2'
    for key,marked,why in [
        ('literal-as-result',b'unsigned short f(void){return 1@;}\n',match),
        ('not-widened',b'int f(unsigned short v){return v@;}\n',integer),
        ('width-into-parameter',b'void g(unsigned short);void f(unsigned v){g(v@);}\n',match),
        ('width-out-of-parameter',b'void g(unsigned);void f(unsigned short v){g(v@);}\n',integer),
        ('assignment',b'unsigned short f(unsigned short v){v=v@;return v;}\n','assignment needs a writable lvalue'),
        ('compound',b'unsigned short f(unsigned short v){v+=v@;return v;}\n','assignment needs a writable lvalue'),
        ('increment',b'int f(unsigned short v){v@++;return 0;}\n','increment needs a writable scalar lvalue'),
        ('unary',b'int f(unsigned short v){return -v@;}\n',integer),
        ('addition',b'int f(unsigned short v){return v+1@;}\n',integer),
        ('conditional',b'unsigned short f(unsigned short v){return 1?v:v@;}\n',integer),
        ('truth',b'int f(unsigned short v){if(v@)return 1;return 0;}\n',integer),
        ('standalone',b'void f(unsigned short v){v@;}\n',unused),
        ('for-value',b'void f(unsigned short v){for(v@;0;){};}\n',unused),
        ('narrow-result-order',b'unsigned short f(void){return @g();}\nunsigned short g(void);\n',visible),
        ('narrow-arg-order',b'void f(unsigned short a){@g(a);}\nvoid g(unsigned short);\n',visible),
        ('narrow-static-order',b'unsigned short f(unsigned short a){return @g(a);}\n'
           b'static unsigned short g(unsigned short a){return a;}\n','static inline function is not yet visible'),
        ('incompatible-result',b'unsigned short f(void);int @f(void);\n','conflicting function declaration'),
        ('incompatible-arg',b'void f(unsigned short);void @f(unsigned int);\n','conflicting parameter type'),
        ('scope-shadow',b'unsigned short f(unsigned short v){unsigned short @v;return v;}\n','duplicate variable'),
        ('frame-over',fit.replace(b'x,y;',b'x,y,@z;'),'automatic array frame exceeds capacity'),
        ('wrong-load-width',read_case(b'__builtin_memcpy(&v,p,@4);'),size2),
        ('wrong-store-width',write_case(b'__builtin_memcpy(p,&v,@8);'),size2),
        ('low-prefix',read_case(b'__builtin_memcpy(&v,p,@0x100000002UL);'),size2),
        ('source-role',b'void f(unsigned char *p){unsigned short v;__builtin_memcpy(p,&@v,2);}\n',
           'fixed byte store requires & of an unsigned scalar parameter'),
        ('dest-role',b'unsigned short f(const unsigned char *p,unsigned short v){__builtin_memcpy(&@v,p,2);return v;}\n',
           'fixed byte copy requires & of a mutable unsigned long local'),
        ('missing-semicolon',write_case(b'__builtin_memcpy(p,&v,2)')[:-2]+b'@}\n',semi),
    ]:
        refused(key,marked,why,mapped=key=='wrong-load-width')

    return dict(fixtures=len(rows)-start_rows,rejects=sum('error'in row for row in rows[start_rows:]),
                unchangedRejections=len(syntax),rawBytes=len(real16),rawSHA=hash_of(real16),
                objectSHA=hash_of(raw),objectBytes=len(raw),textBytes=len(text),copyBytes=17,
                bothCopyInstructions=3,localCalls=2,relocations=0,returnReloadSeparate=True,
                definedValuePairs=65536,offsetPairs=288,transportTuples=256,registersAndStack=True,
                fullFrameAndNeighbors=True,selectiveMake=True,workerLinks=len(links)-start_links,
                matrix=9,pureGcc=4,definedWrongStore=True)

if a.half_baseline:
    record['half']=half_gate(a.half_baseline.resolve())

for name,payload in [('native',record),('manifest',rows),('links',links)]:
    write(out,{name+'.json':(json.dumps(payload,indent=2)+'\n').encode()})
print(json.dumps(record))
