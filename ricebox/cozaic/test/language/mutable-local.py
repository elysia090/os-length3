#!/usr/bin/env python3
"""One initialized mutable byte-pointer home, actual typed views, and exact output."""
import argparse
import frontier
from collections import Counter
from hashlib import sha256
from itertools import product
import json
import os
from pathlib import Path
import subprocess
import sys

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes

p=argparse.ArgumentParser(description=__doc__)
for k in ('compiler','baseline','reference-root','tokenizer','results'):
    p.add_argument('--'+k,type=Path,required=True)
a=p.parse_args()
cli,old,oracle,clang,out=(getattr(a,x).resolve() for x in
                          ('compiler','baseline','reference_root','tokenizer','results'))
out.mkdir(parents=True,exist_ok=False)
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES',
          'MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(k,None)
strict={**env,'PATH':''}
gcc,make=(oracle/'usr/bin'/x for x in ('gcc','make'))
target='x86_64-alpine-linux-musl'
ref=[gcc,f'--sysroot={oracle}',f'-B{oracle}/usr/libexec/gcc/{target}/16.2.0/',
     f'-B{oracle}/usr/bin/','-std=c17','-pedantic-errors','-Wall','-Wextra','-Werror',
     '-Wno-unused-function','-Wno-unused-variable']
def run(argv,d=out,status=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=d,env=settings,capture_output=True,timeout=45)
    assert r.returncode==status,(d,argv,r.returncode,r.stdout,r.stderr)
    return r
def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for k,b in files.items():
        path=d/k;path.parent.mkdir(parents=True,exist_ok=True);path.write_bytes(b)
def read(d,f):
    return (d/f).read_bytes()
def digest(b):
    return sha256(b).hexdigest()
def tokens(pp,d):
    write(d,{'lex.i':pp})
    lines=run([clang,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens','lex.i'],d).stderr.splitlines()
    assert all(b'\tLoc=<' in t for t in lines) and lines[-1].startswith(b'eof '),lines[:4]
    return [t.split(b'\t',1)[0] for t in lines[:-1]]
assert run([gcc,'-dumpmachine']).stdout==target.encode()+b'\n'
assert run([gcc,'-dumpfullversion']).stdout==b'16.2.0\n'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')

word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert digest(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
otter=(here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
words=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
       b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+
       b''.join(otter[34:38])+b'\n'+b''.join(otter[191:209])+
       b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert digest(words)=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
unit=b'''#include "local/word.h"
#include "local/view.h"
u8 *page(const char *, const char *, u64 *);
extern void see_view(u8 *, u64, u64);
extern void reenter_view(u8 *, u8 *, u32);

u8 *lower_page(const char *name, const u8 *src, u32 n, u64 tag) {
    u64 got = 0;
    u8 *p = page(name, "en", &got);
    see_view(p, got, tag);
    lower(p, src, n);
    see_view(p, got, tag + 1UL + VIEW_DELTA);
    return p;
}

unsigned char *forwarded_local(u8 *source, u64 tag) {
    unsigned char *copy = (source);
    see_view(copy, 0UL, tag);
    return copy;
}

u8 *nested_local(u8 *first, u8 *other, u32 depth) {
    u8 *copy = first;
    reenter_view(copy, other, depth);
    return copy;
}
'''
pressure=b'''typedef unsigned long u64;
typedef unsigned char byte;
typedef byte u8;
extern void see_view(u8 *, u64, u64);
extern void see_stack(u64,u64,u64,u64,u64,u64,u8 *,u64,u64,u64,u64,u64,u64,u64,u64,u8 *);

u8 *shadow_home(u8 *outer, u8 *inner, u64 tag) {
    u8 *p = outer;
    see_view(p,0UL,tag);
    {
        u8 *p = inner;
        see_view(p,0UL,tag+1UL);
    }
    see_view(p,0UL,tag+2UL);
    return p;
}

u8 *slot_home(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,u8 *g,u64 h,u64 i,
              u64 j,u64 k,u64 l,u64 m,u64 n,u64 o,u8 *p) {
    unsigned int gap[64];
    u8 *out7 = g;
    u8 *out16 = p;
    see_stack(a,b,c,d,e,f,out7,h,i,j,k,l,m,n,o,out16);
    return out16;
}
'''
control=b'''#include "local/word.h"
u8 *keep_old(u8 *d, const u8 *s, u32 n) {
    lower(d,s,n);
    return d;
}
'''
opts={'local/word.h':word,'local/view.h':b'#define VIEW_DELTA 0u\n'}
edited={**opts,'local/view.h':b'#define VIEW_DELTA 1u\n'}
compile_unit=['-MMD','-c','unit.c']
narrow='narrow integer types are supported only in scalar typedef declarations'
expr='unsupported or missing expression'
integer='expected an integer value'
match='mutable byte local requires a matching pointer initializer'
pending='mutable byte local cannot read its own initializer'
end='expected ; after mutable byte pointer declaration'
rows,raw_rows,blobs,pp_counts=[],[],{},{}
hold_dep=b'unit.o: prior.c stored.h\n'
hold=b''

def preprocessed(d,compare_ref=True):
    pp=run([cli,'-E','-P','unit.c'],d,settings=strict).stdout
    assert run([old,'-E','-P','unit.c'],d,settings=strict).stdout==pp,d
    write(d,{'unit.i':pp})
    count=None
    if compare_ref:
        gcc_pp=run([*ref,'-E','-P','unit.c'],d).stdout
        write(d,{'gcc.i':gcc_pp})
        t=tokens(pp,d)
        assert t==tokens(gcc_pp,d),d
        count=len(t)
    return pp,count

def old_failure(d,expect):
    r=run([old,*compile_unit],d,status=1,settings=strict)
    assert r.stderr==expect and not r.stdout,(d,r.stderr,expect)
    write(d,{'old.err':r.stderr})

def admit(name,files,*,prior=None,unchanged=False,ref_obj=False,origin=None,gcc_syntax_args=()):
    d=out/name;write(d,files)
    pp,count=preprocessed(d)
    if prior:
        old_failure(d,prior)
        assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
        write(d,{'unit.o':hold,'unit.d':hold_dep})
        old_failure(d,prior)
        assert read(d,'unit.o')==hold and read(d,'unit.d')==hold_dep
    run([cli,*compile_unit],d,settings=strict)
    obj,dep=read(d,'unit.o'),read(d,'unit.d')
    assert dep==('unit.o: '+' '.join(files)+'\n').encode(),(name,dep)
    if unchanged:
        run([old,'-MMD','-MT','unit.o','-c','unit.c','-o','old.o'],d,settings=strict)
        assert (read(d,'old.o'),read(d,'old.d'))==(obj,dep)
    if ref_obj:
        for opt in (0,2):
            run([*ref,f'-O{opt}','-fPIE','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c','-o',f'gcc{opt}.o'],d)
            assert read(d,'gcc.d')==dep
    else:
        run([*ref,*gcc_syntax_args,'-fsyntax-only','unit.c'],d)
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if origin:
        phrase,source,line,col=origin
        assert pp.count(phrase)==1
        row.update(locate=[pp.index(phrase)],locations=[dict(file=source,line=line,column=col)])
    rows.append(row)
    blobs[name]=obj;pp_counts[name]=count

def reject(name,marked,why,*,same=False,prior=None,mapped=False,raw=False,gcc_status=None,pp=True):
    d=out/name
    ix=marked.index(b'@');assert marked.count(b'@')==1
    clear=marked.replace(b'@',b'')
    file='bad.h' if mapped else 'unit.c'
    line=marked.count(b'\n',0,ix)+(2 if mapped else 1)
    col=ix-marked.rfind(b'\n',0,ix)
    files={'unit.c':b'#include "bad.h"\r\n','bad.h':b'\r\n'+clear.replace(b'\n',b'\r\n')} if mapped else {'unit.c':clear}
    write(d,files)
    if pp:
        dense,_=preprocessed(d,False)
    error=dict(file=file,line=line,column=col,reason=why)
    expect=f'{file}:{line}:{col}: error: {why}\n'.encode()
    for fresh in (True,False):
        r=run([cli,*compile_unit],d,status=1,settings=strict)
        assert r.stderr==expect and not r.stdout,(name,expect,r.stderr)
        if same or prior:
            old_failure(d,expect if same else prior)
        if fresh:
            assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
            write(d,{'unit.o':hold,'unit.d':hold_dep})
        else:
            assert (read(d,'unit.o'),read(d,'unit.d'))==(hold,hold_dep) and not list(d.glob('.cozaic-*.tmp'))
    write(d,{'diagnostic.txt':expect})
    if gcc_status is not None:
        run([*ref,'-fsyntax-only','unit.c'],d,status=gcc_status)
    rows.append(dict(name=name,inputs=list(files),phase='object',error=error))
    if raw:
        assert pp and not mapped and dense==(clear if clear.endswith(b'\n') else clear+b'\n')
        raw_rows.append(dict(name=name,source=clear.decode(),why=why,offset=ix))

admit('control',{'unit.c':control,'local/word.h':word},unchanged=True)
hold=blobs['control']
def incumbent(line,col,file='unit.c'):
    return f'{file}:{line}:{col}: error: {narrow}\n'.encode()
admit('word-route',{'unit.c':unit,**opts},prior=incumbent(9,5),ref_obj=True,
      origin=(b'u8 *p = page','unit.c',9,5))
admit('edited',{'unit.c':unit,**edited},prior=incumbent(9,5),ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=incumbent(8,5),ref_obj=True)
raw=b'unsigned char *f(unsigned char *q){unsigned char *p=q;return p;}\n'
admit('literal-type',{'unit.c':raw},prior=incumbent(1,36))
admit('quoted-crlf',{'unit.c':b'#include "local/proto.h"\r\n',
                     'local/proto.h':b'\r\n'+raw.replace(b'\n',b'\r\n')},
      prior=incumbent(2,36,'local/proto.h'),origin=(b'unsigned char *p=q','local/proto.h',2,36))
admit('const-cursor',{'unit.c':b'typedef unsigned char u8;\nextern int take(const u8 *);\n'
                              b'int c(const u8 *s){const u8 *p=s;return take(p);}\n'},unchanged=True)
admit('reused-home',{'unit.c':b'void see(unsigned char *);\n'
                              b'unsigned char *f(unsigned char *q){'
                              b'{unsigned char *p=q;see(p);}'
                              b'{unsigned long n=7UL;n=n+1UL;}'
                              b'unsigned char *p=q;return p;}\n'},
      prior=incumbent(2,37))
assert words.count(b' : 0;')==1
reject('actual-words-of',frontier.marked(words),frontier.reason,
       prior=incumbent(11,3),raw=True,gcc_status=0)
old_exact=(
 ('without-init',b'void f(void){@unsigned char *p;}\n',narrow),
 ('double-star',b'void f(unsigned char *q){@unsigned char **p;}\n',narrow),
 ('pointer-array',b'void f(void){@unsigned char *p[2];}\n',narrow),
 ('pointer-const',b'void f(unsigned char *q){@unsigned char *const p=q;}\n',narrow),
 ('no-direct-id',b'void f(unsigned char *q){@unsigned char (*p)=q;}\n',narrow),
 ('comma-no-init',b'void f(unsigned char *q){@unsigned char *p,*r=q;}\n',narrow),
 ('for-init',b'void f(unsigned char *q){for(@unsigned char *p=q;0;) {}}\n',narrow),
 ('static',b'void f(unsigned char *p){@static unsigned char *q=0;}\n',expr),
 ('nominal-other',b'void f(unsigned long *q){unsigned long @*p=q;}\n','expected variable name'),
 ('plain-char',b'void f(const char *q){@char *p;}\n','plain char is outside the admitted scalar types'),
 ('file-object',b'@unsigned char *s;\n',narrow),
 ('pointer-typedef',b'typedef unsigned char @*P;\n','expected scalar typedef name'),
 ('old-deref',b'int f(unsigned char *p){return @*p;}\n',expr),
 ('earlier-lex',b'void f(unsigned char *q){unsigned char *p=q;}\n@float n;\n',
  'C keyword outside the implemented grammar'),
 ('unbraced',b'void f(unsigned char *q){if(1)@unsigned char *p=q;}\n','use a block for declarations'),
 ('existing-const-self',b'int f(const unsigned char *p){{const unsigned char *p=@p;}return 0;}\n',
  'byte cursor cannot read its own initializer'),
)
for name,source,why in old_exact:
    reject(name,source,why,same=True,raw=name in {'without-init','double-star','for-init','existing-const-self'})
reject('earlier-pp',b'void f(unsigned char *q){unsigned char *p=q;}\n#@error no\n',
       'unsupported preprocessing directive',same=True,pp=False)

simple=b'void f(unsigned char *q){'
prefix=simple+b'unsigned char *p='
init_cases=(
 ('scalar-zero',prefix+b'0@;}\n',match,incumbent(1,26)),
 ('wide-zero',prefix+b'0UL@;}\n',match,incumbent(1,26)),
 ('integer-value',b'void f(unsigned long bits){unsigned char *p=bits@;}\n',match,incumbent(1,28)),
 ('const-value',b'void f(const unsigned char *q){unsigned char *p=q@;}\n',match,incumbent(1,32)),
 ('word-out-value',b'void f(unsigned long *out){unsigned char *p=out@;}\n',match,incumbent(1,28)),
 ('char-value',b'void f(const char *q){unsigned char *p=q@;}\n',match,incumbent(1,23)),
 ('self',prefix+b'@p;}\n',pending,incumbent(1,26)),
 ('pending-shadow',simple+b'{unsigned char *q=@q;}}\n',pending,incumbent(1,27)),
 ('same-scope',simple+b'unsigned char *@q=q;}\n','duplicate variable',incumbent(1,26)),
 ('shadow-through-call',b'unsigned char *observe(unsigned char *);\n'
                       b'void f(unsigned char *q){{unsigned char *q=observe(@q);}}\n',
  pending,incumbent(2,27)),
 ('missing-rhs',prefix+b'@;}\n',expr,incumbent(1,26)),
 ('list',prefix+b'q@,*r=q;}\n',end,incumbent(1,26)),
 ('no-semi',prefix+b'q@}\n',end,incumbent(1,26)),
 ('missing-group-end',prefix+b'(q@;}\n','expected )',incumbent(1,26)),
 ('late-callee',b'unsigned char *f(void){unsigned char *p=@late();return p;}\n'
                b'unsigned char *late(void);\n',
  'pointer result requires a visible function declaration',incumbent(1,24)),
)
for name,s,why,p in init_cases:
    reject(name,s,why,prior=p,raw=name in {'const-value','word-out-value','self','pending-shadow',
                                          'shadow-through-call','list','no-semi','late-callee'})
# Keep the original exact crossing as a positive; pointer-choice.py archives
# the prior 11:40 gate and its small exact conditional counterpart.
admit('conditional',{'unit.c':prefix+b'1?q:0;}\n'},prior=incumbent(1,26))
# The exact later assignment refusal is archived by pointer-assign.py.
# These same bytes now rebind the already initialized named home.
admit('assignment',{'unit.c':prefix+b'q;p=q;}\n'},prior=incumbent(1,26),
      gcc_syntax_args=('-Wno-unused-but-set-variable',))
uses=(
 ('truth',b'if(p@)return;}',integer),
 ('bytes',b'@*p=1u;}',expr),
 ('discard',b'p@;}','unsigned char * values may only be forwarded or used in fixed stores'),
 ('change',b'p@++;}','increment needs a writable scalar lvalue'),
)
for name,s,why in uses:
    reject(name,prefix+b'q;'+s+b'\n',why,prior=incumbent(1,26),raw=name=='truth')
# local-byte-index.py archives the exact earlier ignored-bracket error.
reject('index',b'unsigned char *f(unsigned char *q){unsigned char *p=q;return p[0u@];}\n',
       'byte read requires an unsigned long index',prior=incumbent(1,36))
reject('const-target',b'void take(const unsigned char *);\n'+prefix+b'q;take(p@);}\n',
       'expected matching const unsigned char * argument',prior=incumbent(2,26))
reject('old-offset',b'void take(unsigned char *);\n'+prefix+b'q;take(p+1u@);}\n',
       integer,prior=incumbent(2,26))
reject('old-out',b'void take(unsigned long *);\n'+prefix+b'q;take(@&p);}\n',
       'word out argument requires & of a mutable unsigned long local',prior=incumbent(2,26))
reject('fixed-dest',b'void f(unsigned char *q,unsigned long v){unsigned char *p=q;__builtin_memcpy(@p,&v,8);}\n',
       'fixed byte copy requires & of a mutable unsigned long local',prior=incumbent(1,42),raw=True)
old_filler=b''.join(f'unsigned a{i};'.encode() for i in range(95))
admit('past-old-live-cap',{'unit.c':simple+old_filler+b'unsigned char *p=q;}\n'},
      prior=incumbent(1,26+len(old_filler)))
filler=b''.join(f'unsigned a{i};'.encode() for i in range(511))
reject('live-cap',simple+filler+b'unsigned char *@p=q;}\n','too many live variables',raw=True)

def machine(name):
    raw,sec,syms,rels=read_et_rel(out/name/'unit.o')
    by_section={s['name']:s for s in sec}
    ts=by_section['.text'];txt=section_bytes(raw,ts)
    funcs={s['name']:s for s in syms if s['type']==2 and s['section']==ts['index']}
    def body(n):
        s=funcs[n]; assert s['bind']==1
        return txt[s['value']:s['value']+s['size']]
    calls=Counter();literal=0
    for off,i,a in rels:
        ty=i&0xffffffff; sym=syms[i>>32]
        assert txt[off:off+4]==b'\0'*4 and a==-4
        if ty==4:
            assert sym['bind']==1 and txt[off-1]==0xe8
            calls[sym['name']]+=1
        else:
            assert ty==2 and sym['bind']==0 and sym['type']==3 and sym['section']==by_section['.rodata']['index']
            assert txt[off-3:off]==bytes.fromhex('488d05');literal+=1
    if name=='word-route':
        assert calls==Counter({'page':1,'see_view':3,'reenter_view':1}) and literal==1
        low=body('lower_page')
        p=next(off for off,i,_ in rels if syms[i>>32]['name']=='page')+4
        store=bytes.fromhex('488985d0ffffff')
        assert txt[p:p+7]==store and low.count(store)==1
        assert low.count(bytes.fromhex('488b85d0ffffff'))==4
        assert body('forwarded_local').count(bytes.fromhex('488b85f8ffffff488985e8ffffff'))==1
        assert body('nested_local').count(bytes.fromhex('488b85f8ffffff488985e0ffffff'))==1
        s=funcs['lower_page']; lower=funcs['lower']; assert lower['bind']==0
        relsites={off-1 for off,_,__ in rels}
        assert any(s['value']+j not in relsites and s['value']+j+5+
                   int.from_bytes(low[j+1:j+5],'little',signed=True)==lower['value']
                   for j in range(len(low)-4) if low[j]==0xe8)
        return dict(initializerStores=1,reuses=4,privateLower=True,calleeRelocations=dict(calls))
    assert calls==Counter({'see_view':3,'see_stack':1}) and literal==0
    stack=body('slot_home')
    for pat,n in (('488b8510000000',1),('488b8558000000',1),('48898578feffff',1),
                  ('48898570feffff',1),('488b8578feffff',1),('488b8570feffff',2),
                  ('4889442430',1),('4889442478',1)):
        assert stack.count(bytes.fromhex(pat))==n,pat
    shadow=body('shadow_home')
    for pat,n in (('488985e0ffffff',1),('488985d8ffffff',1),('488b85e0ffffff',3),('488b85d8ffffff',1)):
        assert shadow.count(bytes.fromhex(pat))==n,pat
    return dict(localDisplacements=[-392,-400],incomingOutgoingSlots=[7,16],shadowRestored=True)
decoded={name:machine(name) for name in ('word-route','pressure')}
driver=here/'mutable-local-driver.c'
want=b'lower=130 absence=65 recursion=17/153 shadow=257 stack=257 high32=1\n'
write(out,{'expected.stdout':want,'reference-root.txt':str(oracle).encode()+b'\n'})
for opt in (0,2):
    run([*ref,f'-O{opt}','-fPIE','-c',driver,'-o',f'driver{opt}.o'])
links=[]
def link(label,left,right,opt,pie,*,variant='word-route',args=(),status=0,worker=False):
    exe='ref-'+label
    run([*ref,'-'+pie,out/f'driver{opt}.o',out/variant/left,out/'pressure'/right,'-o',exe])
    r=run([out/exe,*args],status=status)
    assert not r.stderr and r.stdout==(b'' if status else want),(label,r)
    write(out,{exe+'.stdout':r.stdout})
    if worker:
        links.append(dict(names=[variant,'pressure'],parts=[left,right],
                          driver=opt,pie=pie,status=status,args=list(args)))
modes=('unit.o','gcc0.o','gcc2.o')
for l,r,opt,pie in product(modes,modes,(0,2),('pie','no-pie')):
    link(f'{l}-{r}-o{opt}-{pie}',l,r,opt,pie,
         worker=(l=='unit.o' or r=='unit.o') and opt==2)
link('changed','unit.o','unit.o',2,'pie',variant='edited',args=('edited',),worker=True)
link('wrong-tag','unit.o','unit.o',2,'no-pie',variant='edited',status=12,worker=True)
# Keep the same wrong-result oracle independent of the compiler under test.
link('wrong-tag-gcc','gcc2.o','gcc2.o',2,'pie',variant='edited',status=12)
san=out/'source-ubsan'
write(san,{'unit.c':unit,'pressure.c':pressure,**opts})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','pressure.c',driver,'-o','checked'],san)
assert run([san/'checked'],san).stdout==want

fixture=out/'make'
write(fixture,{'unit.c':unit,'pressure.c':pressure,'control.c':control,**opts,
               'driver.o':read(out,'driver2.o'),
               'Makefile':b'''app: unit.o pressure.o control.o driver.o
	$(LINKER) $(REF_FLAGS) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d pressure.d control.d
'''})
for name in ('unit.c','pressure.c','control.c','driver.o','local/word.h','local/view.h'):
    os.utime(fixture/name,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
assert run([fixture/'app'],fixture).stdout==want
products=('app','unit.o','pressure.o','control.o','driver.o')
make_dep=b'unit.o: unit.c local/word.h local/view.h\n'
for epoch,edit in ((1700000001,True),(1700000003,False)):
    for n in products:os.utime(fixture/n,(epoch,epoch))
    run([*make_run,'-q','app'],fixture)
    write(fixture,{'local/view.h':(edited if edit else opts)['local/view.h']})
    os.utime(fixture/'local/view.h',(epoch+1,epoch+1))
    run([*make_run,'-q','app'],fixture,status=1)
    run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
    actual=run([fixture/'app',*(['edited'] if edit else [])],fixture)
    assert actual.stdout==want and not actual.stderr
    assert {n for n in products if (fixture/n).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
    assert read(fixture,'unit.o')==blobs['edited' if edit else 'word-route']
    assert read(fixture,'unit.d')==make_dep and read(fixture,'local/word.h')==word
    assert read(fixture,'pressure.o')==blobs['pressure'] and read(fixture,'control.o')==hold
record=dict(fixtures=len(rows),rejects=sum('error' in row for row in rows),
    tokens=pp_counts['word-route'],untouchedWordHeader=digest(word),wordsOfFirst=frontier.position,
    mixedNativeLinks=36,workerLinks=len(links),selectiveMake=True,wrongTagExit=12,
    exactOldFences=len(old_exact)+1,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
