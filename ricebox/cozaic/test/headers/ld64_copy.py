#!/usr/bin/env python3
"""Exact ld64 and ld32, bound local copy effects and x86 object witnesses."""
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
        row.update(locate=[pp.index(b'__builtin_memcpy')],locations=[dict(file='subject.h',line=3,column=46)])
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

run([*ref,'-O2','-c',here/'ld64_copy_driver.c','-o','driver.o'])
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

def reject(name,source,line,col,reason,*,mapped=False,same=False,previous=None):
    d=out/name
    file='subject.h' if mapped else 'unit.c'
    files={'unit.c':quote,'subject.h':crlf(source)} if mapped else {'unit.c':source}
    write(d,files)
    dep=read(out/'header','unit.d')
    write(d,{'unit.o':objects['ld64'],'unit.d':dep})
    r=run([cli,*compile_unit],d,opts=strict,status=1)
    assert not r.stdout and r.stderr==f'{file}:{line}:{col}: error: {reason}\n'.encode(),(name,r.stderr)
    assert read(d,'unit.o')==objects['ld64'] and read(d,'unit.d')==dep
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
    ('lex-sticky',suite(effect+';')+b'float bad;\n',2,1,'C keyword outside the implemented grammar'),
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
    run([*ref,'-O2','-c',here/'ld32_copy_driver.c','-o',argv['driver']])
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

for name,payload in [('native',record),('manifest',rows),('links',links)]:
    write(out,{name+'.json':(json.dumps(payload,indent=2)+'\n').encode()})
print(json.dumps(record))
