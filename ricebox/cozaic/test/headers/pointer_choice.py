#!/usr/bin/env python3
"""Closed mutable-byte choice initializers, exact predecessor fences, and typed ELF."""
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
     '-Wno-unused-function','-Wno-unused-variable','-Wno-unused-parameter']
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
unit=br'''#include "local/word.h"
#include "local/choice.h"
static int ja;
u8 *page(const char *name, const char *lang, u64 *len);
void notice(u8 *, u64, u64);

u8 *choose_page(int mode, const char *name, const u8 *src, u32 count, u64 tag) {
  ja = mode;
  u64 n = 0;
  u8 *p = ja ? page(name, "ja", &n) : 0;
  notice(p, n, tag + CHOICE_DELTA);
  lower(p, src, count);
  return p;
}
'''
reverse=br'''typedef unsigned char byte;
typedef byte u8;
typedef unsigned long u64;
u8 *page(const char *, const char *, u64 *);
u64 decide(u64);
void notice(u8 *, u64, u64);
enum { NONVALUE = 0 };

u8 *reverse_choice(u64 bits, const char *key, u64 tag) {
  u64 n = 7UL;
  u8 *p = decide(bits) ? (0ULL) : page(key, "ja", &n);
  notice(p, n, tag);
  return p;
}

u8 *variable_choice(int mode, u8 *source) {
  u8 *outer = source;
  unsigned char *p = mode ? (outer) : +((NONVALUE));
  return p;
}

u8 *quoted_zero(int mode, u8 *source) {
  u8 *p = mode ? ('\0') : source;
  return p;
}
'''
control=br'''#include "local/word.h"

u8 *choose_control(u8 *p, const u8 *s, u32 n) {
  lower(p, s, n);
  return p;
}

long choose_scalar(int x, unsigned int a, long b) {
  return x ? a : b;
}
'''
assert b''.join(otter[192:194]) in unit and otter[27] in unit
assert digest(unit)=='b60b4f9604879a11306f4d814e0a606e63321a3cb18c5122281602a3a0f3a72f'
opts={'local/word.h':word,'local/choice.h':b'#define CHOICE_DELTA 0u\n'}
edited={**opts,'local/choice.h':b'#define CHOICE_DELTA 1u\n'}
compile_unit=['-MMD','-c','unit.c']
expr='unsupported or missing expression'
integer='expected an integer value'
match='mutable byte local requires a matching pointer initializer'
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

def at(line,col,reason=integer,file='unit.c'):
    return f'{file}:{line}:{col}: error: {reason}\n'.encode()
def old_at(marked,reason=integer,*,skip_lines=0,file='unit.c'):
    ix=marked.index(b'@')
    return at(marked.count(b'\n',0,ix)+1+skip_lines,
              ix-marked.rfind(b'\n',0,ix),reason,file)

admit('control',{'unit.c':control,'local/word.h':word},unchanged=True)
hold=blobs['control']
admit('word-route',{'unit.c':unit,**opts},prior=at(10,40),ref_obj=True,
      origin=(b'u8 *p = ja ?', 'unit.c',10,3))
admit('edited',{'unit.c':unit,**edited},prior=at(10,40),ref_obj=True)
admit('reverse',{'unit.c':reverse},prior=at(11,54,'64-bit integer operation outside scalar transport'),ref_obj=True)
assert pp_counts['word-route']==983 and pp_counts['reverse']==179

P=b'unsigned char *'
def form(e,params=b'int c, unsigned char *s'):
    return P+b'choose('+params+b'){'+P+b'p='+e+b';return p;}\n'
def row(name,expr,params=None,*,reverse_wide=False):
    s=form(expr) if params is None else form(expr,params)
    old=old_at(s,'64-bit integer operation outside scalar transport' if reverse_wide else integer)
    admit(name,{'unit.c':s.replace(b'@',b'')},prior=old)

for i,zero in enumerate((b'0',b'00u',b'0x0L',b'0uL',b'0ll',b'0uLL')):
    row(f'rank-{i}-false-zero',b'c ? s : '+zero+b'@')
    row(f'rank-{i}-true-zero',b'c ? '+zero+b' : s@',reverse_wide=i>=2)
row('integer-condition-compose',b'(c ? 0 : 1) ? (s) : +(0)@')
macro=b'#define EMPTY_TOKEN 0u\n'+form(b'c ? s : EMPTY_TOKEN@')
admit('macro-zero',{'unit.c':macro.replace(b'@',b'')},prior=old_at(macro))
raw=form(b'c ? s : 0@')
admit('quoted-crlf',{'unit.c':b'#include "local/crlf.h"\r\n',
                     'local/crlf.h':b'\r\n'+raw.replace(b'@',b'').replace(b'\n',b'\r\n')},
      prior=old_at(raw,skip_lines=1,file='local/crlf.h'),origin=(b's : 0;', 'local/crlf.h',2,69))
legacy=b'void f(unsigned char *q){unsigned char *p=1?q:0@;}\n'
admit('legacy-mutable-local-positive',{'unit.c':legacy.replace(b'@',b'')},prior=old_at(legacy))
shadow=b'unsigned char *c(unsigned char *q,int test){unsigned char *saved=q;{unsigned char *q=test?saved:0@;return q;}}\n'
admit('same-nominal-shadow',{'unit.c':shadow.replace(b'@',b'')},prior=old_at(shadow))
wrong=unit.replace(b'ja = mode;',b'ja = mode == 0;')
assert wrong!=unit
admit('wrong-selection',{'unit.c':wrong,**opts},prior=at(10,40),ref_obj=True)

reject('actual-words-of',words.replace(b'  if (!p) p = page(name, "en", &n)',b'  if (!p) p = page(name, "en", &n)@',1),'assignment needs a writable lvalue',
       prior=at(11,40),raw=True,gcc_status=0)
for name,expr,args,status in (
    ('two-pointers',b'c ? s : v@',b'int c, unsigned char *s, unsigned char *v',0),
    ('wrong-qualified',b'c ? s : v@',b'int c, unsigned char *s, const unsigned char *v',1),
    ('wrong-other-nominal',b'c ? s : v@',b'int c, unsigned char *s, const char *v',1),
    ('runtime-zero',b'c ? s : z@',b'unsigned int z, int c, unsigned char *s',1),
    ('runtime-zero-plus',b'c ? s : +(z)@',b'unsigned int z, int c, unsigned char *s',1),
    ('constant-near-zero',b'c ? s : 1u@',None,1),
    ('signed-small-wide-nonzero',b'c ? s : 0x80000000L@',None,1),
    ('nonzero-low-limb-zero',b'c ? s : 0x100000000UL@',None,1),
    ('nonzero-high-sign-only',b'c ? s : 0x8000000000000000L@',None,1),
    ('long-long-low-limb-zero',b'c ? s : 0x100000000LL@',None,1),
    ('computed-constant-zero-not-leaf',b'c ? s : 1u-1u@',None,0),
    ('negative-constant-zero-not-leaf',b'c ? s : -0L@',None,0),
    ('wide-cast-zero-not-leaf',b'c ? s : (unsigned long)0u@',None,0),
    ('cast-zero-not-leaf',b'c ? s : (int)0u@',None,0),
    ('halfword-condition',b'c ? @s : 0',b'unsigned short c, unsigned char *s',0),
    ('pointer-condition',b's ? @s : 0',None,0),
    ('whole-parenthesized',b'(c ? s : 0@)',None,0),
    ('nested-true',b'c ? c ? s : 0 @: 0',None,0),
    ('nested-false',b'c ? 0 : c ? s : 0@',None,0),
):
    reject(name,form(expr) if args is None else form(expr,args),integer,same=True,
           raw=name in {'runtime-zero','two-pointers','constant-near-zero','nonzero-low-limb-zero',
                        'pointer-condition','whole-parenthesized','nested-false'},gcc_status=status)
reject('nonzero-wide-reverse',form(b'c ? 0x100000000ULL : s@'),
       '64-bit integer operation outside scalar transport',same=True,gcc_status=1,raw=True)
other=(
 ('qualified-local',b'int sink(const unsigned char *);\nint f(int c,const unsigned char *s){const unsigned char *p=c ? s : 0@;return sink(p);}\n',integer,0),
 ('return-no-mode',P+b'f(int c,'+P+b's){return c ? s : 0@;}\n',integer,0),
 ('argument-no-mode',b'int sink(unsigned char *);int f(int c,'+P+b's){return sink(c ? s : 0@);}\n',integer,0),
 ('argument-group-no-mode',b'int sink(unsigned char *);int f(int c,'+P+b's){return sink((c ? s : 0@));}\n',integer,0),
 ('tail-is-comma',P+b'f(int c,'+P+b's){'+P+b'p=c ? s : 0@, *q=p;return q;}\n',integer,0),
 ('tail-is-brace',b'void f(int c,'+P+b's){'+P+b'p=c ? s : 0@}\n',integer,1),
 ('earlier-lex',b'void f(int c,'+P+b's){'+P+b'p=c ? s : 0;}\n@float x;\n','C keyword outside the implemented grammar',0),
 ('unknown-unselected',form(b'0 ? @missing() : 0'),'unknown function',1),
 ('missing-colon',form(b'c ? s @0'),'expected : in conditional',1),
 ('empty-right',form(b'c ? s : @'),'unsupported or missing expression',1),
 ('late-provider',P+b'f(int c,'+P+b's){'+P+b'p=c ? @later(s) : 0;return p;}\n'+P+b'later('+P+b'q){return q;}\n',
   'pointer result requires a visible function declaration',1),
 ('pending',P+b'f('+P+b's){{'+P+b's=0 ? @s : 0;return s;}}\n',
   'mutable byte local cannot read its own initializer',0),
 ('shadowed-enum',b'enum {ZERO};\n'+P+b'f(int c,'+P+b's){unsigned int ZERO=0;'+P+b'p=c ? s : ZERO@;return p;}\n',integer,1),
 ('for-init',b'void f(int c,unsigned char *s){for(@unsigned char *p=c ? s : 0;0;) {}}\n',
   'narrow integer types are supported only in scalar typedef declarations',0),
 ('no-init',b'void f(void){@unsigned char *p;}\n','narrow integer types are supported only in scalar typedef declarations',0),
 ('integer-only',form(b'c ? 1u : 0u@'),match,1),
)
for name,s,msg,status in other:
    reject(name,s,msg,same=True,gcc_status=status,raw=name in {'argument-no-mode','return-no-mode',
       'argument-group-no-mode','tail-is-comma','tail-is-brace','unknown-unselected','empty-right','late-provider',
       'pending','shadowed-enum','for-init','no-init'})
reject('crlf-retains-error',form(b'c ? s : 0x100000000ULL@'),integer,
       same=True,mapped=True,gcc_status=1)

def tree(n):
    if n==1:return b'0'
    left=n//2
    return b'('+tree(left)+b'+'+tree(n-left)+b')'

fit=form(b'!'+tree(4094)+b' ? s : 0@')
admit('ast-fit',{'unit.c':fit.replace(b'@',b'')},prior=old_at(fit))
reject('ast-over',form(tree(4095)+b' ? s : 0@'),'expression too complex',
       prior=old_at(form(tree(4095)+b' ? s : 0@')),raw=True,gcc_status=0)

def machine(name,symbol,wide):
    raw,sec,syms,rels=read_et_rel(out/name/'unit.o')
    by={s['name']:s for s in sec}
    ts=by['.text'];txt=section_bytes(raw,ts)
    fs={s['name']:s for s in syms if s['type']==2 and s['section']==ts['index']}
    fn=fs[symbol];beg,end=fn['value'],fn['value']+fn['size']
    assert fn['bind']==1
    arm=bytes.fromhex('4885c0' if wide else '85c0')
    guarded=arm+b'\x0f\x84'
    assert txt[beg:end].count(guarded)==1
    test=txt.index(guarded,beg,end);je=test+len(arm)
    rel32=lambda off:int.from_bytes(txt[off:off+4],'little',signed=True)
    otherwise=je+6+rel32(je+2)
    jmp=otherwise-5
    assert je+6<jmp and txt[jmp]==0xe9
    join=otherwise+rel32(jmp+1)
    assert otherwise<join<end
    disp=bytes.fromhex('d8ffffff' if wide else 'c8ffffff')
    store=bytes.fromhex('488985')+disp
    zero=bytes.fromhex('b800000000')
    assert txt[join:join+7]==store and txt[beg:end].count(store)==1
    assert txt[beg:end].count(bytes.fromhex('488b85')+disp)==(2 if wide else 3)
    sites={};calls=Counter();literal=0;private=Counter()
    for off,i,a in rels:
        ty=i&0xffffffff;sym=syms[i>>32]
        assert beg<=off<end and txt[off:off+4]==b'\0'*4 and a==-4
        if ty==4:
            assert sym['bind']==1 and txt[off-1]==0xe8
            sites[sym['name']]=off-1;calls[sym['name']]+=1
        elif ty==2 and sym['section']==by['.rodata']['index']:
            assert sym['bind']==0 and sym['type']==3 and txt[off-3:off]==bytes.fromhex('488d05')
            literal+=1
        else:
            assert ty==2 and sym['name']=='ja' and sym['bind']==0 and sym['type']==1
            assert sym['section']==by['.data']['index']
            private[txt[off-2:off].hex()]+=1
    assert literal==1 and section_bytes(raw,by['.rodata'])==b'ja\0'
    assert calls==Counter({'page':1,'notice':1,**({'decide':1} if wide else {})})
    assert sites['notice']>join
    if wide:
        assert private==Counter() and sites['decide']+5==test
        assert txt[je+6:jmp]==zero and otherwise<sites['page'] and sites['page']+5==join
    else:
        assert private==Counter({'8d15':1,'8b05':1})
        assert je+6<sites['page'] and sites['page']+5==jmp and txt[otherwise:join]==zero
        lower=fs['lower'];assert lower['bind']==0
        assert any(txt[j]==0xe8 and j not in sites.values() and j+5+rel32(j+1)==lower['value']
                   for j in range(join,end-4))
    return dict(test=test,je=je,jmp=jmp,false=otherwise,join=join,store=store.hex(),
                calls=dict(calls),literal=literal,pc32Private=sum(private.values()))
# All six certified zeros establish the identical carrier for their own orientation.
for side in ('true','false'):
    assert len({blobs[f'rank-{i}-{side}-zero'] for i in range(6)})==1
assert blobs['macro-zero']==blobs['quoted-crlf']==blobs['rank-0-false-zero']
decoded={name:machine(name,fn,wide) for name,fn,wide in
         (('word-route','choose_page',False),('reverse','reverse_choice',True))}
driver=here/'pointer_choice_driver.c'
want=b'lower=130 skipped=65 selected-null=65 reverse=256 identity=257 page=259 control=256 high32=1\n'
write(out,{'expected.stdout':want,'reference-root.txt':str(oracle).encode()+b'\n'})
for opt in (0,2):
    run([*ref,f'-O{opt}','-fPIE','-c',driver,'-o',f'driver{opt}.o'])
links=[]
def link(label,left,right,opt,pie,*,variant='word-route',args=(),status=0,worker=False):
    exe='ref-'+label
    run([*ref,'-'+pie,out/f'driver{opt}.o',out/variant/left,out/'reverse'/right,'-o',exe])
    r=run([out/exe,*args],status=status)
    assert not r.stderr and r.stdout==(b'' if status else want),(label,r)
    write(out,{exe+'.stdout':r.stdout})
    if worker:
        links.append(dict(names=[variant,'reverse'],parts=[left,right],
                          driver=opt,pie=pie,status=status,args=list(args)))
modes=('unit.o','gcc0.o','gcc2.o')
for l,r,opt,pie in product(modes,modes,(0,2),('pie','no-pie')):
    link(f'{l}-{r}-o{opt}-{pie}',l,r,opt,pie,
         worker=(l=='unit.o' or r=='unit.o') and opt==2)
link('changed','unit.o','unit.o',2,'pie',variant='edited',args=('edited',),worker=True)
link('wrong-tag','unit.o','unit.o',2,'no-pie',variant='edited',status=31,worker=True)
link('wrong-choice','unit.o','unit.o',2,'pie',variant='wrong-selection',status=31,worker=True)
link('wrong-choice-gcc','gcc2.o','gcc2.o',2,'no-pie',variant='wrong-selection',status=31)
san=out/'source-ubsan'
write(san,{'unit.c':unit,'reverse.c':reverse,**opts,
           'narrow.c':reverse.replace(b'decide(bits) ?',b'(unsigned int)decide(bits) ?')})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','reverse.c',driver,'-o','checked'],san)
assert run([san/'checked'],san).stdout==want
run([*ref,'-O2','unit.c','narrow.c',driver,'-o','narrowed'],san)
assert not run([san/'narrowed'],san,status=33).stdout

fixture=out/'make'
write(fixture,{'unit.c':unit,'reverse.c':reverse,'control.c':control,**opts,
               'driver.o':read(out,'driver2.o'),
               'Makefile':b'''app: unit.o reverse.o control.o driver.o
	$(LINKER) $(REF_FLAGS) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d reverse.d control.d
'''})
for name in ('unit.c','reverse.c','control.c','driver.o','local/word.h','local/choice.h'):
    os.utime(fixture/name,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
assert run([fixture/'app'],fixture).stdout==want
products=('app','unit.o','reverse.o','control.o','driver.o')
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
    assert read(fixture,'reverse.o')==blobs['reverse'] and read(fixture,'control.o')==hold
record=dict(fixtures=len(rows),rejects=sum('error' in row for row in rows),tokens=pp_counts['word-route'],
    untouchedWordHeader=digest(word),wordsOfFirst='12:35',mixedNativeLinks=36,workerLinks=len(links),
    selectiveMake=True,wrongSelectionExit=31,wrongWideExit=33,payloadRankOriented=12,
    sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},runtime=want.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
