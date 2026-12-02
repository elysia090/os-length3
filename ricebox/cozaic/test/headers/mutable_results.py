#!/usr/bin/env python3
"""Exact scalar byte-pointer result, current ELF carrier and typed reference links."""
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
#include "local/choice.h"

/* Authored ordinary adapters; the included word routines are unchanged. */
u8 *lower_result(u8 *dst, const u8 *src, u32 n) {
  lower(dst, src, n);
  return dst;
}
extern unsigned char *select_bytes(const u8 *key, u64 tag);
u8 *borrow_result(const u8 *key, u64 tag) {
  return select_bytes(key, tag);
}
extern u64 observe_bytes(u8 *dst, u64 tag);
u64 lower_observe(u8 *dst, const u8 *src, u32 n, u64 tag) {
  return observe_bytes(lower_result(dst, src, n), tag);
}
u8 *identity_result(u8 *value) { return value; }
unsigned char *identity_result(unsigned char *);
u8 *select_result(u8 *left, unsigned char *right, int use_right) {
  if (use_right && SELECT_RIGHT) return right;
  return left;
}
'''
pressure=b'''typedef unsigned char u8;
typedef unsigned long u64;
extern u8 *select_bytes(const u8 *, u64);
extern u64 observe_slots(u64, u64, u64, u64, u64, u64, u8 *,
                         u64, u64, u64, u64, u64, u64, u64, u64, u8 *);

u8 *route_slots(u64 a1, u64 a2, u64 a3, u64 a4, u64 a5, u64 a6, u8 *a7,
                u64 a8, u64 a9, u64 a10, u64 a11, u64 a12, u64 a13,
                u64 a14, u64 a15, u8 *a16) {
  observe_slots(a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12,
                a13, a14, a15, a16);
  return a16;
}

u64 bridge_slots(const u8 *key, u64 tag) {
  return observe_slots(0x100000001UL, 0x100000002UL, 0x100000003UL,
      0x100000004UL, 0x100000005UL, 0x100000006UL, select_bytes(key, tag),
      0x100000008UL, 0x100000009UL, 0x10000000aUL, 0x10000000bUL,
      0x10000000cUL, 0x10000000dUL, 0x10000000eUL, 0x10000000fUL,
      select_bytes(key, tag + 2UL));
}
'''
control=b'''#include "local/word.h"

/* Already supported same behavior without computing a pointer result. */
void observe_control(u8 *dst, const u8 *src, u32 n) {
  lower(dst, src, n);
}
'''
opts={'local/word.h':word,'local/choice.h':b'#define SELECT_RIGHT 1\n'}
edited={**opts,'local/choice.h':b'#define SELECT_RIGHT 0\n'}
compile_unit=['-MMD','-c','unit.c']
narrow='narrow integer types are supported only in scalar typedef declarations'
visibility='pointer result requires a visible function declaration'
matching='expected matching unsigned char * return value'
integer='expected an integer value'
expr='unsupported or missing expression'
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
oldtype=lambda line,col,file='unit.c':f'{file}:{line}:{col}: error: {narrow}\n'.encode()
admit('word-route',{'unit.c':unit,**opts},prior=oldtype(5,1),ref_obj=True,
      origin=(b'u8 *lower_result','unit.c',5,1))
admit('edited',{'unit.c':unit,**edited},prior=oldtype(5,1),ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=oldtype(3,8),ref_obj=True)
admit('former-store-pointer-return',{'unit.c':b'unsigned char *f(void);\n'},prior=oldtype(1,1))
admit('mapped-crlf',{'unit.c':b'#include "local/proto.h"\r\n',
                     'local/proto.h':b'\r\nextern unsigned char *from_header(void);\r\n'},
      prior=oldtype(2,8,'local/proto.h'),origin=(b'unsigned char *from_header','local/proto.h',2,8))
admit('alias-chain',{'unit.c':b'''typedef unsigned char base;
typedef base bytes;
bytes *f(bytes *p);
extern unsigned char *f(unsigned char *p){return (p);}
'''},
      prior=oldtype(3,1))
admit('scope-twin',{'unit.c':b'unsigned char *f(unsigned char *p){{int p=1;if(p)p++;}return p;}\n'},prior=oldtype(1,1))
# The prototype occupies the last existing Fn slot; repeating it needs no row.
head=b''.join(f'int p{i}(void);\n'.encode() for i in range(127))
admit('fn-cap',{'unit.c':head+b'unsigned char *pick(void);\nunsigned char *pick(void);\n'},prior=oldtype(128,1))
assert pp_counts['word-route']==1041 and pp_counts['pressure']==216
# The unchanged source still stops at its independent pointer assignment.
# The separately admitted out-formal and local retain their own histories.
reject('unchanged-words-of',words.replace(b'  if (!p) p = page(name, "en", &n)',b'  if (!p) p = page(name, "en", &n)@',1),'assignment needs a writable lvalue',
       prior=oldtype(3,1),raw=True,gcc_status=0)
old_exact=(
 ('pointer-object',b'extern @unsigned char *x;\n',narrow),
 ('plain-static',b'@static unsigned char *f(unsigned char *p){return p;}\n',
  'only file-scope static inline function definitions are supported'),
 ('static-inline',b'static inline @unsigned char *f(unsigned char *p){return p;}\n',narrow),
 ('const-result',b'const @unsigned char *f(void);\n',narrow),
 ('other-result',b'@signed char *f(void);\n',narrow),
 ('star-at-eof',b'@unsigned char *',narrow),
 ('name-at-eof',b'@unsigned char *f',narrow),
 ('double-star',b'@unsigned char **f(void);\n',narrow),
 ('indirect-declarator',b'@unsigned char (*f)(void);\n',narrow),
 ('star-qualifier',b'@unsigned char *const f(void);\n',narrow),
 ('pointer-typedef',b'typedef unsigned char @*T;\n','expected scalar typedef name'),
 ('automatic-object',b'int main(void){@unsigned char *x;return 0;}\n',narrow),
 ('main',b'@unsigned char *main(void){return 0;}\n',narrow),
 ('later-alias',b'@byte *f(void);\ntypedef unsigned char byte;\n','expected int, unsigned int, or declared type name'),
 ('old-integer-return',b'unsigned long f(unsigned char *p){return p@;}\n',integer),
 ('earlier-lex',b'unsigned char *f(void);\n@float x;\n','C keyword outside the implemented grammar'),
)
for name,source,why in old_exact:
    reject(name,source,why,same=True,raw=name in {'pointer-object','star-at-eof','name-at-eof','old-integer-return'})
reject('earlier-pp',b'unsigned char *f(void);\n#@error sentinel\n',
       'unsupported preprocessing directive',same=True,pp=False)
# These additional errors are within newly admitted heads. Check exact
# incumbent and current failures, not GCC diagnostics on invalid source.
now_checked=(
 ('late-result',b'int f(void){return @g();}\nunsigned char *g(void);\n',visibility,oldtype(2,1)),
 ('late-destination',b'unsigned char *pick(void);\nvoid f(void){@sink(pick());}\nvoid sink(unsigned char *x){}\n',
  'pointer forwarding requires a visible function declaration',oldtype(1,1)),
 ('different-nominal',b'unsigned char *f(const unsigned char *p){return p@;}\n',matching,oldtype(1,1)),
 ('char-nominal',b'unsigned char *f(const char *p){return p@;}\n',matching,oldtype(1,1)),
 ('integer-bits',b'unsigned char *f(unsigned long x){return x@;}\n',matching,oldtype(1,1)),
 ('null-literal',b'unsigned char *f(void){return 0@;}\n',matching,oldtype(1,1)),
 ('wide-null-literal',b'unsigned char *f(void){return 0UL@;}\n',matching,oldtype(1,1)),
 ('missing-return-value',b'unsigned char *f(void){return @;}\n',expr,oldtype(1,1)),
 ('missing-return-semicolon',b'unsigned char *f(unsigned char *p){return p@}\n',
  'expected ; after return',oldtype(1,1)),
 ('wrong-redeclaration',b'unsigned char *pick(void);\nunsigned long @pick(void);\n',
  'conflicting function declaration',oldtype(1,1)),
 ('wrong-formal-type',b'unsigned char *pick(unsigned char *);\nunsigned char *@pick(const unsigned char *);\n',
  'conflicting parameter type',oldtype(1,1)),
 ('wrong-formal-count',b'unsigned char *pick(void);\nunsigned char *@pick(int);\n',
  'conflicting function declaration',oldtype(1,1)),
 ('duplicate-body',b'unsigned char *f(unsigned char *p){return p;}\nunsigned char *@f(unsigned char *p){return p;}\n',
  'duplicate function definition',oldtype(1,1)),
 ('return-through-shadow',b'unsigned char *pick(void);\nunsigned char *f(int pick){return @pick();}\n',
  'a local scalar cannot be called',oldtype(1,1)),
 ('no-implicit-decay',b'unsigned char *pick(void);\nunsigned char *f(void){return @pick;}\n',
  'unknown variable',oldtype(1,1)),
 ('discard-result',b'unsigned char *pick(void);\nvoid f(void){pick()@;}\n',
  'unsigned char * values may only be forwarded or used in fixed stores',oldtype(1,1)),
 ('int-via-call',b'unsigned char *pick(void);\nunsigned long f(void){return pick()@;}\n',integer,oldtype(1,1)),
 ('int-formal',b'unsigned char *pick(void); void take(unsigned long);\nvoid f(void){take(pick()@);}\n',integer,oldtype(1,1)),
 ('const-formal',b'unsigned char *pick(void); void take(const unsigned char *);\nvoid f(void){take(pick()@);}\n',
  'expected matching const unsigned char * argument',oldtype(1,1)),
 ('ordinary-truth',b'unsigned char *pick(void);\nvoid f(void){if(pick()@)return;}\n',integer,oldtype(1,1)),
 ('pointer-comparison',b'unsigned char *pick(void);\nint f(void){return pick()==pick()@;}\n',integer,oldtype(1,1)),
 ('pointer-choice',b'unsigned char *pick(void);\nunsigned char *f(int x){return x ? pick() : pick()@;}\n',integer,oldtype(1,1)),
 ('pointer-deref',b'unsigned char *pick(void);\nint f(void){return @*pick();}\n',expr,oldtype(1,1)),
 ('pointer-subscript',b'unsigned char *pick(void);\nunsigned char *f(void){return pick()@[0u];}\n',
  'expected ; after return',oldtype(1,1)),
 ('pointer-add',b'unsigned char *pick(void);\nunsigned char *f(void){return pick()+1u@;}\n',integer,oldtype(1,1)),
 ('pointer-cast',b'unsigned char *pick(void);\nunsigned long f(void){return @(unsigned long)pick();}\n',
  '64-bit integer casts are outside scalar transport',oldtype(1,1)),
 ('pointer-address',b'unsigned char *pick(void);\nvoid f(void){@&pick();}\n',expr,oldtype(1,1)),
 ('pointer-assign',b'unsigned char *pick(void);\nvoid f(unsigned char *p){p=pick()@;}\n',
  'assignment needs a writable lvalue',oldtype(1,1)),
 ('copied-result',b'unsigned char *pick(void);\nvoid f(unsigned int x){__builtin_memcpy(@pick(),&x,4);}\n',
  'fixed byte copy requires & of a mutable unsigned long local',oldtype(1,1)),
)
for name,source,why,previous in now_checked:
    reject(name,source,why,prior=oldtype(2,1,'bad.h') if name=='const-formal' else previous,mapped=name=='const-formal',
           raw=name in {'late-result','different-nominal','integer-bits','null-literal',
                        'missing-return-semicolon','discard-result','pointer-assign'})
reject('fn-over',head+b'int p127(void);\nunsigned char *@pick(void);\n','too many functions',prior=oldtype(129,1))
# Keep exactly 47999 live ever-lexed records before EOF, then prove one
# excess record still fails at the token cap before declaration checks.
filler=b'int keeprows(void){'+b';'*47989+b'}\n'
reject('star-cap-eof',filler+b'@unsigned char *',narrow,same=True,raw=True)
reject('name-cap-eof',filler.replace(b';}',b'}',1)+b'@unsigned char *x',narrow,same=True,raw=True)
reject('over-token-cap',filler+b'unsigned char *@x','token capacity exceeded',same=True,raw=True)

def machine(name):
    raw,sec,syms,rels=read_et_rel(out/name/'unit.o')
    text_sec=next(s for s in sec if s['name']=='.text')
    text=section_bytes(raw,text_sec)
    funcs={s['name']:s for s in syms if s['type']==2 and s['section']==text_sec['index']}
    def body(n):
        s=funcs[n]
        assert s['bind']==1
        return text[s['value']:s['value']+s['size']]
    def after(n,callee):
        start=funcs[n]['value'];end=start+funcs[n]['size']
        candidates=[off for off,i,a in rels if start<off<end and syms[i>>32]['name']==callee]
        assert len(candidates)==1,(n,callee,candidates)
        return text[candidates[0]+4:end]
    for off,i,a in rels:
        assert i&0xffffffff==4 and a==-4 and text[off-1:off+4]==bytes.fromhex('e800000000')
    names=Counter(syms[i>>32]['name'] for _,i,_ in rels)
    if name=='word-route':
        assert names==Counter({'select_bytes':1,'lower_result':1,'observe_bytes':1})
        assert body('identity_result').endswith(bytes.fromhex('488b85f8ffffffc9c30f0b'))
        assert after('borrow_result','select_bytes')==bytes.fromhex('c9c30f0b')
        assert after('lower_observe','lower_result').startswith(bytes.fromhex('48890424'))
        lower=funcs['lower'];assert lower['bind']==0
        tail=body('lower_result')
        # Existing private lower call is patched directly; check its
        # actual destination, excluding the following read of dst.
        epilogue=bytes.fromhex('488b85f8ffffffc9c30f0b')
        assert tail.endswith(epilogue)
        call=len(tail)-len(epilogue)-5
        assert tail[call]==0xe8
        disp=int.from_bytes(tail[call+1:call+5],'little',signed=True)
        assert funcs['lower_result']['value']+call+5+disp==lower['value']
        return dict(homeToRax=1,callResultMoves=0,privateLower=1,plt32=dict(names))
    assert names==Counter({'select_bytes':2,'observe_slots':2})
    body16=body('route_slots')
    for pat in ('488b8510000000','488b8558000000','4889442430','4889442478'):
        assert body16.count(bytes.fromhex(pat))==1,pat
    assert after('route_slots','observe_slots').endswith(bytes.fromhex('488b8580ffffffc9c30f0b'))
    return dict(seventhAndSixteenthIngress=True,fullOutgoingSlots=True,plt32=dict(names))
decoded={name:machine(name) for name in ('word-route','pressure')}

driver=here/'mutable_result_driver.c'
want=b'lower=455+2 observed=65 lookups=480 selections=192 slotcalls=384 high32=1\n'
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
link('wrong-branch','unit.o','unit.o',2,'no-pie',variant='edited',status=22,worker=True)
# Keep the same wrong-result oracle independent of the compiler under test.
link('wrong-branch-gcc','gcc2.o','gcc2.o',2,'pie',variant='edited',status=22)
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
for name in ('unit.c','pressure.c','control.c','driver.o','local/word.h','local/choice.h'):
    os.utime(fixture/name,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
assert run([fixture/'app'],fixture).stdout==want
products=('app','unit.o','pressure.o','control.o','driver.o')
make_dep=b'unit.o: unit.c local/word.h local/choice.h\n'
for epoch,edit in ((1700000001,True),(1700000003,False)):
    for n in products:os.utime(fixture/n,(epoch,epoch))
    run([*make_run,'-q','app'],fixture)
    write(fixture,{'local/choice.h':(edited if edit else opts)['local/choice.h']})
    os.utime(fixture/'local/choice.h',(epoch+1,epoch+1))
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
    mixedNativeLinks=36,workerLinks=len(links),selectiveMake=True,wrongSelectorExit=22,
    exactOldFences=len(old_exact)+4,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
