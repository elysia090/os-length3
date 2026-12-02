#!/usr/bin/env python3
"""Borrowed unsigned-long out parameters, exact frame addressing and typed ABI."""
import argparse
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
u8 *page(const char *, const char *, u64 *);
#include "local/adjust.h"
extern void see_page(u8 *, u64);
extern void write_length(u64 *, u64);
extern void reenter_word(u64 *, u32);

u64 english_page(const char *name, u64 mark) {
    u64 n = 0;
    see_page(page(name, "en", &n), mark);
    return n + WORD_PAGE_EXTRA;
}

u64 japan_page(const char *name, u64 mark) {
    u64 n = 0;
    see_page(page(name, "ja", &n), mark);
    return n;
}

u8 *lower_with_length(u8 *dst, const u8 *src, u32 len, u64 *n) {
    lower(dst, src, len);
    write_length(n, len);
    return dst;
}

u64 report_lower(u8 *dst, const u8 *src, u32 len, u64 mark) {
    u64 n = 0;
    see_page(lower_with_length(dst, src, len, &n), mark);
    return n;
}

void relay_english_inner(const char *name, u64 *actual, u64 mark) {
    see_page(page(name, "en", actual), mark);
}

void relay_english(const char *name, unsigned long int *actual, u64 mark) {
    relay_english_inner(name, actual, mark);
}

u64 nested_length(u32 depth, u64 seed) {
    u64 n = seed;
    reenter_word(&n, depth);
    return n;
}
'''
pressure=b'''typedef unsigned long base;
typedef base u64;
extern void observe_alias(u64 *, u64 *, unsigned int);
extern void inspect_slots(u64, u64, u64, u64, u64, u64, unsigned long *,
                         u64, u64, u64, u64, u64, u64, u64, u64, u64 *);

u64 alias_shadow(u64 seed) {
    u64 n = seed;
    observe_alias(&n, &n, 1u);
    {
        u64 n = seed ^ 0x0101010101010101UL;
        observe_alias(&n, &n, 2u);
    }
    return n;
}

u64 send_slots(u64 seed) {
    u64 a = seed;
    unsigned int gap[64];
    u64 b = seed ^ 0x55aa55aa55aa55aaUL;
    inspect_slots(0x100000001UL, 0x100000002UL, 0x100000003UL,
        0x100000004UL, 0x100000005UL, 0x100000006UL, &a,
        0x100000008UL, 0x100000009UL, 0x10000000aUL, 0x10000000bUL,
        0x10000000cUL, 0x10000000dUL, 0x10000000eUL, 0x10000000fUL, &b);
    return a ^ b;
}

void route_slots(u64 a, u64 b, u64 c, u64 d, u64 e, u64 f, u64 *g, u64 h,
                 u64 i, u64 j, u64 k, u64 l, u64 m, u64 n, u64 o, u64 *p) {
    inspect_slots(a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p);
}
'''
control=b'''#include "local/word.h"

u8 *keep_lower_result(u8 *dst, const u8 *src, u32 n) {
    lower(dst, src, n);
    return dst;
}
'''
opts={'local/word.h':word,'local/adjust.h':b'#define WORD_PAGE_EXTRA 0u\n'}
edited={**opts,'local/adjust.h':b'#define WORD_PAGE_EXTRA 1u\n'}
compile_unit=['-MMD','-c','unit.c']
narrow='narrow integer types are supported only in scalar typedef declarations'
end='expected closing parenthesis'
expr='unsupported or missing expression'
expected_out='expected matching unsigned long * argument'
address_error='word out argument requires & of a mutable unsigned long local'
integer='expected an integer value'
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

def admit(name,files,*,prior=None,unchanged=False,ref_obj=False,origin=None):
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
        run([*ref,'-fsyntax-only','unit.c'],d)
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
    return f'{file}:{line}:{col}: error: {end}\n'.encode()
admit('word-route',{'unit.c':unit,**opts},prior=incumbent(2,42),ref_obj=True,
      origin=(b'*);','unit.c',2,42))
admit('edited',{'unit.c':unit,**edited},prior=incumbent(2,42),ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=incumbent(3,31),ref_obj=True)
admit('exact-raw-formal',{'unit.c':b'void sink(unsigned long *);\n'},prior=incumbent(1,25))
admit('quoted-crlf',{'unit.c':b'#include "local/proto.h"\r\n',
    'local/proto.h':b'\r\nextern unsigned char *page(const char *, const char *, unsigned long *);\r\n'},
    prior=incumbent(2,70,'local/proto.h'),origin=(b'*);','local/proto.h',2,70))
admit('alias-chain',{'unit.c':b'''typedef unsigned long first;
typedef first word;
void write_word(word *);
extern void write_word(unsigned long int *);
void relay(word *p){write_word(p);}
'''},prior=incumbent(3,22))
fns=b''.join(f'int a{i}(void);\n'.encode() for i in range(127))
admit('fn-cap',{'unit.c':fns+b'void wout(unsigned long *);\nvoid wout(unsigned long *);\n'},prior=incumbent(128,25))
reject('actual-words-of',words.replace(b'  if (!p) p = page(name, "en", &n)',b'  if (!p) p = page(name, "en", &n)@',1),
       'assignment needs a writable lvalue',prior=incumbent(3,42),raw=True,gcc_status=0)
old_exact=(
 ('main',b'int main(unsigned long @*p){return 0;}\n',end),
 ('word-result',b'unsigned long @*result(void);\n','expected declaration name'),
 ('word-global',b'extern unsigned long @*p;\n','expected declaration name'),
 ('word-local',b'int unit(void){unsigned long @*p;return 0;}\n','expected variable name'),
 ('word-alias-object',b'typedef unsigned long @*Ptr;\n','expected scalar typedef name'),
 ('other-width',b'void sink(unsigned int @*p);\n',end),
 ('other-rank',b'void sink(unsigned long long @*p);\n',end),
 ('signed-long',b'void sink(long @*p);\n',end),
 ('const-placement',b'void sink(@const unsigned long *p);\n',
  'const-qualified automatic/parameter types outside subset'),
 ('pointer-qualifier',b'void sink(unsigned long @*const p);\n',end),
 ('double-star',b'void sink(unsigned long @**p);\n',end),
 ('array',b'void sink(unsigned long @*p[2]);\n',end),
 ('abstract-eof',b'void sink(unsigned long @*',end),
 ('named-eof',b'void sink(unsigned long @*out',end),
 ('borrowed-callback',b'void f(void (*each)(const unsigned char *, unsigned long @*, unsigned int));\n',
  'expected , after borrowed callback second parameter'),
 ('ordinary-address',b'int f(void){unsigned long n=0UL;return @&n;}\n',expr),
 ('wrong-sink-address',b'void sink(unsigned long);\nvoid f(void){unsigned long n=0UL;sink(@&n);}\n',expr),
 ('static-formal',b'@static void sink(unsigned long *out){}\n',
  'only file-scope static inline function definitions are supported'),
 ('static-inline-formal',b'static inline void sink(unsigned long @*out){}\n',end),
 ('earlier-lex',b'extern void sink(unsigned long *);\n@float value;\n',
  'C keyword outside the implemented grammar'),
)
for name,s,why in old_exact:
    reject(name,s,why,same=True,raw=name in {'main','word-result','abstract-eof','named-eof','static-formal','borrowed-callback'})
reject('earlier-pp',b'void sink(unsigned long *);\n#@error early\n',
       'unsupported preprocessing directive',same=True,pp=False)
prev=incumbent(1,25)
head=b'void sink(unsigned long *);\n'
bad_addresses=(
 ('parameter',b'void f(unsigned long n){sink(@&n);}\n'),
 ('readonly',b'void f(void){const unsigned long n=0UL;sink(@&n);}\n'),
 ('unbound',b'void f(void){sink(@&unknown);}\n'),
 ('global',b'unsigned n=0u;void f(void){sink(@&n);}\n'),
 ('shadow-rank',b'void f(void){unsigned long n=0UL;{unsigned long long n=0ULL;sink(@&n);}}\n'),
 ('other-rank-place',b'void f(void){unsigned long long n=0ULL;sink(@&n);}\n'),
 ('signed-place',b'void f(void){long n=0L;sink(@&n);}\n'),
 ('object-width',b'void f(void){unsigned n=0u;sink(@&n);}\n'),
 ('pointer-to-pointer',b'void f(unsigned long *p){sink(@&p);}\n'),
 ('indexed-place',b'void f(void){unsigned n[2];sink(@&n[0]);}\n'),
 ('offset',b'void f(void){unsigned long n=0UL;sink(@&n+1);}\n'),
 ('postfix',b'void f(void){unsigned long n=0UL;sink(@&n++);}\n'),
 ('grouped-name',b'void f(void){unsigned long n=0UL;sink(@&(n));}\n'),
 ('missing-id',b'void f(void){sink(@&);}\n'),
 ('missing-close',b'void f(void){unsigned long n=0UL;sink(@&n;}\n'),
)
for name,s in bad_addresses:
    reject(name,head+s,address_error,prior=prev,
           raw=name in {'parameter','readonly','unbound','shadow-rank','missing-close','missing-id'})
closed=(
 ('grouped-address',b'void f(void){unsigned long n=0UL;sink((@&n));}\n',expr),
 ('unary-nested',b'void f(void){unsigned long n=0UL;sink(+@&n);}\n',expr),
 ('binary-nested',b'void f(void){unsigned long n=0UL;sink(0+@&n);}\n',expr),
 ('missing-semi',b'void f(void){unsigned long n=0UL;sink(&n)@}\n','expected ; after expression'),
 ('other-pointer',b'void f(unsigned char *p){sink(p@);}\n',expected_out),
 ('integer-other',b'void f(unsigned long n){sink(n@);}\n',expected_out),
 ('null-ordinary',b'void f(void){sink(0@);}\n',expected_out),
 ('pointer-redecl',b'void sink(unsigned long long @*);\n',end),
 ('conflict',b'void @sink(unsigned char *);\n','conflicting parameter type'),
 ('arity',b'void f(void){@sink();}\n','wrong number of call arguments'),
 ('discard',b'void f(unsigned long *p){p@;}\n','unsigned long * values may only be forwarded as call arguments'),
 ('deref',b'void f(unsigned long *p){@*p=1UL;}\n',expr),
 ('pointer-writable',b'void f(unsigned long *p){p=0@;}\n','assignment needs a writable lvalue'),
 ('pointer-return',b'unsigned long f(unsigned long *p){return p@;}\n',integer),
 ('pointer-offset',b'void f(unsigned long *p){sink(p+1u@);}\n',integer),
 ('pointer-copy-dest',b'void f(unsigned long *p,unsigned long n){__builtin_memcpy(@p,&n,8);}\n',
  'fixed byte copy requires & of a mutable unsigned long local'),
 ('pointer-copy-source',b'void f(unsigned long *p){unsigned long n;__builtin_memcpy(&n,@p,8);}\n',
  'fixed byte copy requires a const unsigned char * parameter'),
)
for name,s,why in closed:
    reject(name,head+s,why,prior=prev,raw=name in {'missing-semi','other-pointer','pointer-copy-dest','null-ordinary'})
reject('late-constructor',b'void f(void){unsigned long n=0UL;later(@&n);}\nvoid later(unsigned long *p){}\n',
       expr,prior=incumbent(2,26),raw=True)
reject('late-forward',b'void f(unsigned long *p){@later(p);}\nvoid later(unsigned long *p){}\n',
       'pointer forwarding requires a visible function declaration',prior=incumbent(1,22),raw=True)
reject('late-alias',b'void sink(@word *p);\ntypedef unsigned long word;\n',
       'expected int, unsigned int, or declared type name',same=True)
reject('old-matching-byte',head+b'void bytes(unsigned char *p);\nvoid f(unsigned long *p){bytes(p@);}\n',
       'expected matching unsigned char * argument',prior=prev)
filler=b'int keeprows(void){'+b';'*47986+b'}\n'
reject('star-cap-eof',filler+b'void sink(unsigned long @*',end,same=True,raw=True)
reject('name-cap-eof',filler.replace(b';}',b'}',1)+b'void sink(unsigned long @*out',end,same=True,raw=True)
reject('over-token-cap',filler+b'void sink(unsigned long *@out','token capacity exceeded',same=True,raw=True)
reject('fn-over',fns+b'int a127(void);\nvoid @wout(unsigned long *);\n','too many functions',
       prior=incumbent(129,25))

def machine(name):
    raw,sec,syms,rels=read_et_rel(out/name/'unit.o')
    index={s['name']:s for s in sec}
    text=section_bytes(raw,index['.text'])
    funcs={s['name']:s for s in syms if s['type']==2 and s['section']==index['.text']['index']}
    def body(n):
        s=funcs[n]
        assert s['bind']==1
        return text[s['value']:s['value']+s['size']]
    calls=Counter()
    literal=0
    for off,i,a in rels:
        typ=i&0xffffffff;s=syms[i>>32]
        assert text[off:off+4]==b'\0'*4
        if typ==4:
            assert a==-4 and s['bind']==1 and text[off-1]==0xe8
            calls[s['name']]+=1
        else:
            assert typ==2 and s['bind']==0 and s['type']==3 and s['section']==index['.rodata']['index']
            assert text[off-3:off]==bytes.fromhex('488d05') and a+4 in (0,3,6)
            literal+=1
    if name=='word-route':
        assert calls==Counter({'page':3,'see_page':4,'lower_with_length':1,'relay_english_inner':1,
                               'write_length':1,'reenter_word':1}) and literal==3
        for n in ('english_page','japan_page'):
            b=body(n)
            # Third argument: exactly a direct LEA in RAX from the local
            # home, followed by the existing full-width positional store.
            assert b.count(bytes.fromhex('488d85e8ffffff4889442410'))==1
        n=funcs['lower_with_length'];lower=funcs['lower']
        assert lower['bind']==0
        pcs={off-1 for off,_,__ in rels}
        assert any(n['value']+i not in pcs and n['value']+i+5+
                   int.from_bytes(b[i+1:i+5],'little',signed=True)==lower['value']
                   for b in [body('lower_with_length')]
                   for i in range(len(b)-4) if b[i]==0xe8)
        return dict(leaHomeToRax=2,literalPc32=literal,callNames=dict(calls),privateLower=True)
    assert calls==Counter({'observe_alias':2,'inspect_slots':2}) and not literal
    send=body('send_slots');forward=body('route_slots');alias=body('alias_shadow')
    for v in ('488d85f0ffffff4889442430','488d85e8feffff4889442478'):
        assert send.count(bytes.fromhex(v))==1,v
    for v in ('488b8510000000','488b8558000000','4889442430','4889442478'):
        assert forward.count(bytes.fromhex(v))==1,v
    for v in ('488d85f0ffffff','488d85e8ffffff'):
        assert alias.count(bytes.fromhex(v))==2,v
    return dict(twoNamesShareHome=True,nestedShadowDistinct=True,wideDisp=-280,stackSlots=[7,16],
                callNames=dict(calls))
decoded={name:machine(name) for name in ('word-route','pressure')}
driver=here/'word_out_driver.c'
want=b'lower=130+1 pages=130 absent=65 reentry=17/153 alias=257/514 stack=514\n'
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
link('wrong-length','unit.o','unit.o',2,'no-pie',variant='edited',status=12,worker=True)
# Keep the same wrong-result oracle independent of the compiler under test.
link('wrong-length-gcc','gcc2.o','gcc2.o',2,'pie',variant='edited',status=12)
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
for name in ('unit.c','pressure.c','control.c','driver.o','local/word.h','local/adjust.h'):
    os.utime(fixture/name,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
assert run([fixture/'app'],fixture).stdout==want
products=('app','unit.o','pressure.o','control.o','driver.o')
make_dep=b'unit.o: unit.c local/word.h local/adjust.h\n'
for epoch,edit in ((1700000001,True),(1700000003,False)):
    for n in products:os.utime(fixture/n,(epoch,epoch))
    run([*make_run,'-q','app'],fixture)
    write(fixture,{'local/adjust.h':(edited if edit else opts)['local/adjust.h']})
    os.utime(fixture/'local/adjust.h',(epoch+1,epoch+1))
    run([*make_run,'-q','app'],fixture,status=1)
    run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
    actual=run([fixture/'app',*(['edited'] if edit else [])],fixture)
    assert actual.stdout==want and not actual.stderr
    assert {n for n in products if (fixture/n).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
    assert read(fixture,'unit.o')==blobs['edited' if edit else 'word-route']
    assert read(fixture,'unit.d')==make_dep and read(fixture,'local/word.h')==word
    assert read(fixture,'pressure.o')==blobs['pressure'] and read(fixture,'control.o')==hold
record=dict(fixtures=len(rows),rejects=sum('error' in row for row in rows),
    tokens=pp_counts['word-route'],untouchedWordHeader=digest(word),wordsOfFirst='12:35',
    mixedNativeLinks=36,workerLinks=len(links),selectiveMake=True,wrongLengthExit=12,
    exactOldFences=len(old_exact)+5,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
