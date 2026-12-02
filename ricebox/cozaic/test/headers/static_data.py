#!/usr/bin/env python3
"""Scoped private dwords: source ordinals, GOT separation and typed mixed ELF."""
import argparse
import ctypes
from hashlib import sha256
from itertools import product
import json
import os
from pathlib import Path
import struct
import subprocess
import sys

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes

ap=argparse.ArgumentParser(description=__doc__)
for k in ('compiler','baseline','reference-root','tokenizer','results'):
    ap.add_argument('--'+k,type=Path,required=True)
a=ap.parse_args()
cli,old,refroot,tok,out=(getattr(a,k).resolve() for k in ('compiler','baseline','reference_root','tokenizer','results'))
out.mkdir(parents=True,exist_ok=False)
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for key in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
            'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(key,None)
empty={**env,'PATH':''}
ld=env.get('CC_LINKER','cc')
def run(av,d=out,*,status=0,settings=env):
    r=subprocess.run(list(map(str,av)),cwd=d,env=settings,capture_output=True,timeout=40)
    assert r.returncode==status,(av,d,r.returncode,r.stdout,r.stderr)
    return r
def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for n,b in files.items():
        p=d/n;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(b)
def sha(b):return sha256(b).hexdigest()
gcc,make=(refroot/'usr/bin'/x for x in ('gcc','make'))
target=run([gcc,'-dumpmachine']).stdout.strip().decode()
version=run([gcc,'-dumpfullversion']).stdout.strip().decode()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={refroot}',f'-B{refroot}/usr/libexec/gcc/{target}/{version}/',f'-B{refroot}/usr/bin/',
     '-std=c17','-pedantic-errors','-Wall','-Wextra','-Werror','-Wno-unused-variable']
def tokens(pp,d):
    write(d,{'tokens.i':pp})
    t=run([tok,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens','tokens.i'],d).stderr.splitlines()
    assert all(b'\tLoc=<' in i for i in t),t[:4]
    return [i.split(b'\t',1)[0] for i in t if not i.startswith(b'eof ')]
rows=[]
argv=['-MMD','-c','unit.c']
stock=b''
def admitted(name,files,*,existing=False,ref_obj=False,old_error=None,loc=None):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,settings=empty).stdout
    assert pp==run([old,'-E','-P','unit.c'],d,settings=empty).stdout
    write(d,{'unit.i':pp})
    count=len(tokens(pp,d))
    assert tokens(pp,d)==tokens(run([*ref,'-E','-P','unit.c'],d).stdout,d)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    if old_error is not None:
        r=run([old,*argv],d,settings=empty,status=1)
        assert r.stderr==old_error and not r.stdout and not list(d.glob('unit.[od]')),(name,r)
        write(d,{'old.err':r.stderr,'unit.o':stock,'unit.d':b'held previous dependencies\n'})
        assert run([old,*argv],d,settings=empty,status=1).stderr==old_error
        assert (d/'unit.o').read_bytes()==stock and (d/'unit.d').read_bytes()==b'held previous dependencies\n'
    run([cli,*argv],d,settings=empty)
    image=(d/'unit.o').read_bytes()
    assert (d/'unit.d').read_bytes()==dep
    if existing:
        run([old,*argv,'-MT','unit.o','-o','old.o'],d,settings=empty)
        assert (d/'old.o').read_bytes()==image and (d/'old.d').read_bytes()==dep,name
    if ref_obj:
        for i in (0,2):
            run([*ref,f'-O{i}','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c','-o',f'gcc{i}.o'],d)
            assert (d/'gcc.d').read_bytes()==dep,(name,(d/'gcc.d').read_bytes())
    elif not name.startswith('intrinsic-'):
        run([*ref,'-fsyntax-only','unit.c'],d)
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if loc:
        mark,file,line,column=loc
        assert pp.count(mark)==1
        row.update(locate=[pp.index(mark)],locations=[dict(file=file,line=line,column=column)])
    rows.append(row)
    return image,count

def refused(name,marked,reason,*,previous=None,unchanged=False,gcc_status=None,raw=False):
    d=out/name
    at=marked.index('@')
    line=marked.count('\n',0,at)+(1 if raw else 2)
    col=at-marked.rfind('\n',0,at)
    clear=marked.replace('@','')
    files={'unit.c':(clear+'\n').encode()} if raw else {
        'unit.c':b'#include "case.h"\r\n','case.h':('\r\n'+clear.replace('\n','\r\n')+'\r\n').encode()}
    file=list(files)[-1]
    expect=f'{file}:{line}:{col}: error: {reason}\n'.encode()
    write(d,files)
    failure=run([cli,*argv],d,settings=empty,status=1)
    assert failure.stderr==expect and not failure.stdout and not list(d.glob('unit.[od]')),(name,failure,expect)
    write(d,{'unit.o':stock,'unit.d':b'held previous dependencies\n'})
    assert run([cli,*argv],d,settings=empty,status=1).stderr==expect
    if unchanged or previous:
        r=run([old,*argv],d,settings=empty,status=1)
        assert r.stderr==(expect if unchanged else previous) and not r.stdout,(name,r)
        (d/'old.err').write_bytes(r.stderr)
    assert (d/'unit.o').read_bytes()==stock and (d/'unit.d').read_bytes()==b'held previous dependencies\n'
    assert not list(d.glob('.cozaic-*.tmp'))
    if gcc_status is not None:
        run([*ref,'-Wno-unused-function','-fsyntax-only','unit.c'],d,status=gcc_status)
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file=file,line=line,column=col,reason=reason)))
    if raw:
        dense=run([cli,'-E','-P','unit.c'],d,settings=empty).stdout
        assert dense==(clear+'\n').encode()
        raw_rows.append(dict(name=name,why=reason,offset=at,source=clear+'\n'))
raw_rows=[]
fixture=here/'fixture'
header=(fixture/'local/lp64_transport.h').read_bytes()
truth=(fixture/'lp64_truth.c').read_bytes()
stock,_=admitted('control',{'unit.c':truth,'local/lp64_transport.h':header},existing=True,ref_obj=True)
src=(here/'lp64_truth_driver.c').read_bytes().splitlines(keepends=True)
assert src[12]==b'static unsigned int trace;\n'
cal=b''.join(src[1:3]+src[12:25])+b'''void set_trace(unsigned n){trace=n;}
unsigned get_trace(void){return trace;}
'''
legacy='only file-scope static inline function definitions are supported'
cal_obj,count=admitted('calibration',{'unit.c':cal},ref_obj=True,
                    old_error=f'unit.c:3:1: error: {legacy}\n'.encode())
otter=(here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
decl=b''.join(otter[i-1] for i in (28,30,31))
width=otter[364]
assert decl==b'static int ja;\nstatic int screen;\nstatic u32 width = 80;\n'
assert width.strip()==b'if (w >= 40 && w <= 400) width = w;'
app=b'''typedef unsigned int u32;
#include "state.h"
u32 otter_width(u32 w) {
'''+width+b'''    return width;
}
int otter_mode(int a,int b){ja=a;screen=b;return ja+screen;}
'''
app_obj,_=admitted('otter-state',{'unit.c':app,'state.h':decl},ref_obj=True,
                  old_error=f'state.h:1:1: error: {legacy}\n'.encode(),
                  loc=(b'static int ja','state.h',1,1))
quote=b'#include "body.h"\r\n'
crlf=lambda b:b.replace(b'\n',b'\r\n')
quoted={'unit.c':quote,'body.h':crlf(app),'state.h':crlf(decl)}
assert admitted('quoted',quoted,loc=(b'static u32 width','state.h',3,1))[0]==app_obj
edit={**quoted,'state.h':crlf(decl.replace(b'80',b'81'))}
edit_obj,_=admitted('edited',edit,ref_obj=True)
assert [(x,y) for x,y in zip(app_obj,edit_obj) if x!=y]==[(80,81)] and len(app_obj)==len(edit_obj)
near=b'''typedef unsigned Scalar;
static Scalar trace;
static Scalar trace = 42u;
static Scalar trace;
static int step(int x) {return x+1;}
unsigned private_add(unsigned n){trace+=n;return trace+step(1);}
extern unsigned externally_visible;
unsigned with_public(void){return externally_visible+trace;}
void take_literal(const char *);
void named_literal(void){trace++; take_literal("view");}
'''
near_obj,_=admitted('near-collision',{'unit.c':near},ref_obj=True)
admitted('wrong-value',{'unit.c':near.replace(b'42u',b'43u')},ref_obj=True)
old_shape=b'static int x=1;int f(void){return x;}'
admitted('former-static-definition',{'unit.c':b'#include "bad.h"\r\n','bad.h':b'// header\r\n'+old_shape+b'\r\n'},
         old_error=f'bad.h:2:1: error: {legacy}\n'.encode())
admitted('unreferenced',{'unit.c':b'static int alone;\nstatic unsigned second=-1;\n'})
admitted('same-name-local-auto',{'unit.c':b'static int state;\nint f(void){int state=1;return state;}\n'})
admitted('type-nominal',{'unit.c':b'enum {seed=7};typedef unsigned W;\nstatic W state=seed;\nunsigned f(void){return state;}\n'})
admitted('intrinsic-late-private',{'unit.c':b'unsigned f(void){return __builtin_ctz(8u);}\nstatic int __builtin_ctz;\n'})

# Distinct histories share a single private data row or preserve first errors.
for n,s,reason,same,gstat,raw in (
    ('later','int f(void){return @late;}\nstatic int late;',
     'static scalar data is not yet visible',False,1,True),
    ('late-enum','enum{later=0};int f(void){return later;}\nstatic int @later;',
     'enumerator conflicts with an ordinary declaration',False,1,False),
    ('fn-first','int g(void);static int @g;', 'only int/unsigned scalar global data is supported',False,1,False),
    ('data-first','static int g;int @g(void);','invalid or conflicting function declaration',False,1,False),
    ('type-first','typedef int T;static int @T;','typedef conflicts with an ordinary declaration',False,1,False),
    ('data-then-type','static int T;typedef int @T;','typedef conflicts with an ordinary declaration',False,1,False),
    ('tag-okay-collision','struct T{int x,y;};static int T;enum{@T};',
     'enumerator conflicts with an ordinary declaration',False,1,False),
    ('same-name-different-type','static int g;static unsigned @g;','conflicting scalar data type',False,1,False),
    ('twice','static int n=1;static int @n=2;','duplicate scalar data definition',False,1,True),
    ('not-constant','static int n=@undeclared;','expected scalar integer initializer',False,1,True),
    ('unsupported-initializer','static int n=1@+2;','expected ; after scalar data',False,0,False),
    ('public-first','int n=1;static int @n;', 'conflicting scalar data linkage',False,1,False),
    ('private-first','static int n;extern int @n;', 'conflicting scalar data linkage',False,0,False),
    ('static-old-array','@static int n[2];',legacy,True,0,False),
    ('static-old-pointer','@static int *n;',legacy,True,0,False),
    ('static-old-long','@static unsigned long n=2;',legacy,True,0,False),
    ('static-old-const','@static const int n=1;',legacy,True,0,False),
    ('static-old-prototype','@static int n(void);',legacy,True,0,False),
    ('static-inline-data','static inline int @n=2;','static inline requires a function definition',True,1,False),
    ('no-mixed-declarators','static int n=0@,m=1;','expected ; after scalar data',False,0,False),
    ('intrinsic-early-private','static int __builtin_ctz;unsigned f(void){return @__builtin_ctz(8u);}',
     'unknown function',False,None,True),
    ('intrinsic-late-public','unsigned f(void){return @__builtin_ctz(8u);}\nint __builtin_ctz=0;',
     'unknown function',True,None,True),
):
    refused(n,s,reason,unchanged=same,gcc_status=gstat,raw=raw)
# Keep the original source while it reaches the still-unsupported
# pointer assignment. The earlier result, out-formal and local refusals are
# replayed against their own predecessor in the corresponding gates.
words=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
       b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+
       b''.join(otter[34:38])+b'\n'+b''.join(otter[191:209])+
       b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert sha(words)=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
refused('words-of',words.decode().rstrip('\n').replace('  if (!p) p = page(name, "en", &n)','  if (!p) p = page(name, "en", &n)@',1),
        'assignment needs a writable lvalue',
        previous=f'unit.c:2:1: error: {legacy}\n'.encode(),gcc_status=0,raw=True)
cap=''.join(f'static unsigned row{i};\n' for i in range(128))
admitted('data-cap',{'unit.c':(cap+'static unsigned row127=4;\nstatic unsigned row127;\n'
                            'unsigned f(void){return row127;}\n').encode()})
refused('data-over-cap',cap+'static unsigned @extra;', 'too many global scalar symbols',gcc_status=0,raw=True)

def elf(name,expected):
    raw,sections,syms,rels=read_et_rel(out/name/'unit.o')
    sec={x['name']:x for x in sections}
    d=sec['.data']; text=section_bytes(raw,sec['.text'])
    loc={s['name']:s for s in syms if s['bind']==0 and s['type']==1}
    assert d['type']==1 and d['flags']==3 and set(loc)==set(expected)
    assert d['size']==4*len(expected),(name,d,loc)
    for n,value in expected.items():
        s=loc[n]
        assert s['section']==d['index'] and s['size']==4 and s['value']%4==0
        off=d['start']+s['value']
        assert int.from_bytes(raw[off:off+4],'little')==value
    reads=addr=literal=public=0
    for off,info,addend in rels:
        sym=syms[info>>32]; kind=info&0xffffffff
        if sym['name'] in loc and sym==loc[sym['name']]:
            assert kind==2 and addend==-4 and text[off:off+4]==b'\0'*4
            if text[off-2:off]==b'\x8b\x05':reads+=1
            elif text[off-3:off]==b'\x48\x8d\x15':addr+=1
            else:raise AssertionError((name,off,text[off-3:off].hex()))
        elif kind==2:
            assert not sym['name'] and sym['type']==3 and sym['section']==sec['.rodata']['index']
            assert text[off-3:off]==b'\x48\x8d\x05' and addend==-4
            literal+=1
        elif kind==9:
            assert sym['bind']==1 and addend==-4 and text[off-3:off]==b'\x48\x8b\x15'
            public+=1
    if name=='near-collision':
        assert sec['.symtab']['info']==5
        assert any(s['bind']==0 and s['type']==2 and s['name']=='step' for s in syms)
        assert section_bytes(raw,sec['.rodata'])==b'view\0'
    return dict(reads=reads,addresses=addr,literal=literal,got=public)
decoded={
    'calibration':elf('calibration',{'trace':0}),
    'otter':elf('otter-state',{'ja':0,'screen':0,'width':80}),
    'near':elf('near-collision',{'trace':42}),
    'unreferenced':elf('unreferenced',{'alone':0,'second':0xffffffff}),
    'formerlyRefused':elf('former-static-definition',{'x':1}),
}
assert decoded['formerlyRefused']==dict(reads=1,addresses=0,literal=0,got=0)
assert decoded['calibration']['reads'] and decoded['calibration']['addresses']
assert decoded['near']==dict(reads=2,addresses=2,literal=1,got=1),decoded['near']

# True C prototypes are compiled together separately as a strict syntax check,
# and their independent objects are linked reciprocally in PIE/non-PIE.
driver=(here/'static_data_driver.c').read_bytes()
# Avoid merging independent private names or a public name into the same
# virtual TU. Check each input with only the declaration it shares.
prototypes=driver[driver.index(b'typedef'):driver.index(b'unsigned externally_visible')]
for n in ('calibration','otter-state','near-collision','control'):
    d=out/n
    write(d,{'prototypes.c':prototypes+(d/'unit.c').read_bytes()})
    run([*ref,'-fsyntax-only','prototypes.c'],d)
for i in (0,2):
    run([*ref,f'-O{i}','-c',here/'static_data_driver.c','-o',f'driver{i}.o'])
write(out,{'expected.stdout':b'1542 trace producers, 1 literal and private/public checks, 801 Otter width transitions, 16 truth rows\n'})
want=(out/'expected.stdout').read_bytes()
variants=('unit.o','gcc0.o','gcc2.o')
links=[]
total=0
for u,o,c,g,pie in product(variants,variants,variants,(0,2),('pie','no-pie')):
    exe=out/'linked'
    run([ld,'-'+pie,f'driver{g}.o',f'calibration/{u}',f'otter-state/{o}',f'near-collision/{c}',
         'control/unit.o','-o',exe])
    assert run([exe]).stdout==want
    total+=1
    if u==o==c=='unit.o' or ((u,o,c).count('unit.o')==1 and len({u,o,c})==2):
        links.append(dict(names=['calibration','otter-state','near-collision','control'],
                          parts=[u,o,c,'unit.o'],driver=g,pie=pie))
for name,status,args in [('edited',0,['edited']),('wrong-value',10,[])]:
    app_case='edited' if name=='edited' else 'otter-state'
    near_case='wrong-value' if name=='wrong-value' else 'near-collision'
    run([ld,'-pie','driver2.o','calibration/unit.o',f'{app_case}/unit.o',f'{near_case}/unit.o',
         'control/unit.o','-o','defined-control'])
    assert run([out/'defined-control',*args],status=status).stdout==(want if status==0 else b'')
    links.append(dict(names=['calibration',app_case,near_case,'control'],driver=2,pie='pie',status=status,args=args))
san=['-O2','-fsanitize=undefined','-fno-sanitize-recover=all']
san_objects=[]
for name in ('calibration','near-collision','otter-state','control'):
    d=out/name
    run([*ref,*san,'-c','unit.c','-o','source-ubsan.o'],d)
    san_objects.append(d/'source-ubsan.o')
run([*ref,*san,'-c',here/'static_data_driver.c','-o','driver-source-ubsan.o'])
run([ld,'-fsanitize=undefined','-no-pie','driver-source-ubsan.o',*san_objects,'-o','pinned-source-ubsan'])
assert run([out/'pinned-source-ubsan'],settings={**env,'UBSAN_OPTIONS':'halt_on_error=1'}).stdout==want
m=out/'make'
write(m,{**quoted,'independent.c':near,'Makefile':b'''all: unit.o independent.o
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d independent.d
'''})
cmd=[make,'--no-print-directory',f'COZAIC={cli}']
run(cmd,m); un=(m/'independent.o').read_bytes()
dep=b'unit.o: unit.c body.h state.h\n'
assert (m/'unit.d').read_bytes()==dep and (m/'unit.o').read_bytes()==app_obj
run([*cmd,'-q'],m)
for state,expected in ((edit,edit_obj),(quoted,app_obj)):
    write(m,{'state.h':state['state.h']})
    r=run(cmd,m)
    assert b'-c unit.c' in r.stdout and b'-c independent.c' not in r.stdout
    assert (m/'unit.o').read_bytes()==expected and (m/'unit.d').read_bytes()==dep
    assert (m/'independent.o').read_bytes()==un
    run([*cmd,'-q'],m)

# Serializer starts with valid source even when the eventual ELF is too large.
# Independently construct the prefix through the local object's Relas.
capacity=512*1024
repeats=8200
late=b'static int g;\nint f(void){\n'+b'g=g;'*repeats+b'\nreturn 0;}\n'
frame=bytes.fromhex('55 48 89 e5 48 81 ec 00 00 00 00')
assign=bytes.fromhex('48 8d 15 00 00 00 00 52 8b 05 00 00 00 00 5a 89 02')
text=frame+assign*repeats+bytes.fromhex('b8 00 00 00 00 c9 c3 0f 0b')
ident=b'\x7fELF\x02\x01\x01'+bytes(9)
prefix=struct.pack('<16sHHIQQQIHHHHHH',ident,1,62,1,0,0,0,0,64,0,0,64,9,8)+text
data_start=(len(prefix)+3)&~3
prefix+=bytes((-len(prefix))%4+4) # align, then the four real tentative bytes
prefix+=bytes((-len(prefix))%8)
prefix+=b''.join(struct.pack('<QQq',len(frame)+len(assign)*i+base,(2<<32)|2,-4)
                 for i in range(repeats) for base in (3,10))
assert len(prefix)>capacity
prefix=prefix[:capacity]
assert prefix[data_start:data_start+4]==bytes(4)

lib=out/'candidate-raw.so'
raw_flags=['-fsanitize=undefined','-fno-sanitize-recover=all'] if env.get('STATIC_DATA_RAW_UBSAN') else []
run([ld,'-std=c11','-O2','-fPIC','-shared',*raw_flags,here.parents[1]/'src/compiler.c','-o',lib])
core=ctypes.CDLL(str(lib))
for k in ('compiler_input','compiler_output','compiler_error'):getattr(core,k).restype=ctypes.c_void_p
core.compiler_run.argtypes=(ctypes.c_uint,)
core.compiler_run.restype=ctypes.c_uint
core.compiler_error_at.restype=ctypes.c_uint
ip,op=core.compiler_input(),core.compiler_output()
def compile_raw(src):
    ctypes.memmove(ip,src,len(src))
    n=core.compiler_run(len(src))
    ptr=core.compiler_error()
    assert (ip,op)==(core.compiler_input(),core.compiler_output())
    return n,ctypes.string_at(ptr).decode() if ptr else None,core.compiler_error_at()
good=(out/'quoted/unit.i').read_bytes()
assert compile_raw(good)==(len(app_obj),None,0)
old_span=ctypes.string_at(op,capacity)
assert old_span[:len(app_obj)]==app_obj
for row in raw_rows:
    assert compile_raw(row['source'].encode())==(0,row['why'],row['offset'])
    assert ctypes.string_at(op,capacity)==old_span
assert compile_raw(late)==(0,'module exceeds output capacity',0)
assert ctypes.string_at(op,capacity)==prefix
# After a late failure, only the returned positive span is a new object;
# bytes outside its length may still belong to the failed serialization.
assert compile_raw(good)==(len(app_obj),None,0)
assert ctypes.string_at(op,len(app_obj))==app_obj
write(out,{'serialize-over.c':late,'serialize-prefix.bin':prefix})

report=dict(fixtures=len(rows),rejections=sum('error' in x for x in rows),raw=len(raw_rows),mixedLinks=total,
            originalCalibrationTokens=count,objects=[sha(x) for x in (cal_obj,app_obj,near_obj,stock)],
            scopes=decoded,serializerPrefix=sha(prefix),selectiveMake=True,pinnedSourceUBSan=True,pinned=f'{target}/{version}')
for key,value in [('manifest',rows),('links',links),('raw',raw_rows),('native',report)]:
    write(out,{key+'.json':(json.dumps(value,indent=2)+'\n').encode()})
print(json.dumps(report))
