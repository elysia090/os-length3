#!/usr/bin/env python3
"""Closed mutable byte-pointer rebinding, exact predecessor fences, and typed ELF."""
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
     '-Wno-unused-function','-Wno-unused-variable','-Wno-unused-parameter',
     '-Wno-unused-but-set-variable','-Wno-unused-but-set-parameter','-Wno-parentheses']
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
# Use the genuine four-line fallback body prefix, not Otter's file provider.
unit=(br'''#include "local/word.h"
#include "local/observe.h"
static int ja;
u8 *page(const char *, const char *, u64 *);
void ready(u8 *, u64, u64);

u32 watch_page(int mode, const char *name, const u8 *src, u32 count, u64 tag) {
  ja = mode;
'''+b''.join(otter[192:196])+br'''  ready(p, n, tag);
  lower(p, src, count);
  return 101u + OBSERVE_DELTA;
}
''')
pressure=br'''typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
u8 *select_byte(u8 *, u64);
void observe_byte(u8 *, u64);

u8 *copy_assign(u8 *left, u8 *right) {
  u8 *p=left;
  p=right;
  return p;
}
u8 *call_assign(int gate, u8 *before, u64 key) {
  u8 *p=before;
  if (gate) p=select_byte(p,key);
  return p;
}
u8 *shadow_assign(u8 *outer, u8 *inner, u8 *right, u64 key) {
  u8 *p=outer;
  {
    u8 *p=inner;
    p=select_byte(right,key);
    observe_byte(p,key);
  }
  observe_byte(p,key+1u);
  return p;
}
u8 *two_assignments(u8 *from, u8 *mid, u8 *end, u64 key) {
  u8 *p=from;
  p=mid;
  p=select_byte(p,key);
  observe_byte(end,key);
  return p;
}
u8 *far_assign(u8 *from,u8 *to) {
  u32 pad[44];
  u8 *p=from;
  p=to;
  return p;
}
'''
control=br'''#include "local/word.h"

u8 *control(u8 *p, const u8 *s, u32 n) {
  u8 *dst=n?p:0;
  lower(dst,s,n);
  return dst;
}

unsigned int old_integer_if(int a, unsigned long b) {
  if (!a) return 79u;
  if (!b) return 81u;
  if (b && a) return 83u;
  return 85u;
}
'''
assert otter[27] in unit and digest(unit)=='b8a253e3130469a9f8495087d84de13e5390553bdac6265ed3b8542f7d901306'
opts={'local/word.h':word,'local/observe.h':b'#define OBSERVE_DELTA 0u\n'}
edited={**opts,'local/observe.h':b'#define OBSERVE_DELTA 1u\n'}
compile_unit=['-MMD','-c','unit.c']
expr='unsupported or missing expression'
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

assign='assignment needs a writable lvalue'
def at(line,col,reason=assign,file='unit.c'):
    return f'{file}:{line}:{col}: error: {reason}\n'.encode()
def mark(source,line,col):
    lines=source.splitlines(keepends=True)
    i=sum(map(len,lines[:line-1]))+col-1
    assert i<=len(source)
    return source[:i]+b'@'+source[i:]

admit('control',{'unit.c':control,'local/word.h':word},unchanged=True)
hold=blobs['control']
admit('word-route',{'unit.c':unit,**opts},prior=at(11,35),ref_obj=True,
      origin=(b'if (!p) p = page(name, "en", &n);','unit.c',11,3))
admit('edited',{'unit.c':unit,**edited},prior=at(11,35),ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=at(9,10),ref_obj=True)
site=b'p = page(name, "en", &n)'
mask=b'n = n + 0'.ljust(len(site))
projected=words.replace(site,mask,1)
assert digest(projected)=='29b39c821b5b22c49f496dac5b921a483c6e78dfd026d26be26d7c982acad08e'
prior_if=words.replace(b'  if (!p) p = page',b'  if (!0) p = page',1)
assert digest(prior_if)=='1a65ccc0ea0d42bdab0a2c151d2e7d2ab14d2505ec753647f1e70ce29530df98'
const_char_cast='const-qualified automatic/parameter types outside subset'
reject('words-of',mark(words,20,52),const_char_cast,prior=at(12,35),raw=True,gcc_status=0)
reject('words-crlf',mark(words,20,52),const_char_cast,prior=at(13,35,file='bad.h'),mapped=True,gcc_status=0)
reject('diagnostic-only-next',mark(projected,20,52),const_char_cast,prior=at(17,22,integer),raw=True,gcc_status=0)
reject('prior-if-derivative',mark(prior_if,20,52),const_char_cast,prior=at(12,35),raw=True,gcc_status=0)
grammar='C keyword outside the implemented grammar'
narrow='narrow integer types are supported only in scalar typedef declarations'
typed=b'typedef unsigned char u8; unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; '
called=b'unsigned char *g(unsigned char *); void take(unsigned char *); unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; '
direct=typed+b'p=r; return p;}\n'
admit('direct',{'unit.c':direct},prior=at(1,102))
admit('forward-source',{'unit.c':called+b'p=g(p); return p;}\n'},prior=at(1,142))
admit('group-source',{'unit.c':typed+b'p=(r); return p;}\n'},prior=at(1,104))
admit('call-group-source',{'unit.c':called+b'p=(g(p)); return p;}\n'},prior=at(1,144))
admit('source-self',{'unit.c':typed+b'p=p; return p;}\n'},prior=at(1,102))
reject('semicolon-null',typed+b'p=0@; return p;}\n',assign,same=True,raw=True,gcc_status=0)
admit('typed-null-call',{'unit.c':b'unsigned char *null(void); void f(unsigned char *q){unsigned char *p=q;p=null();}\n'},prior=at(1,80))
reject('wrong-pointee',b'void f(unsigned char *q,const unsigned char *r){unsigned char *p=q;p=r@;}\n',assign,same=True,raw=True,gcc_status=1)
reject('other-nominal',b'void f(const unsigned char *q,const unsigned char *r){const unsigned char *p=q;p=r@;}\n',assign,same=True,raw=True,gcc_status=0)
reject('formal',b'void f(unsigned char *p,unsigned char *r){p=r@;}\n',assign,same=True,raw=True,gcc_status=0)
reject('group-target',typed+b'(p)=r@;return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('group-whole',typed+b'(p=r@);return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('return-target',typed+b'return p=r@;}\n',assign,same=True,raw=True,gcc_status=0)
reject('return-group',typed+b'return (p=r@);}\n',assign,same=True,raw=True,gcc_status=0)
reject('actual-argument',called+b'take(p=r@); return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('condition',typed+b'if(p=r@) return p;return q;}\n',assign,same=True,raw=True,gcc_status=0)
reject('const-local',b'void f(unsigned char *q,unsigned char *r){@unsigned char * const p=q;p=r;}\n',narrow,same=True,raw=True,gcc_status=1)
reject('chained',typed+b'p=r=q@;return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('ordinary-init-wider',typed+b'unsigned char *s = (p=r@); return s;}\n',assign,same=True,raw=True,gcc_status=0)
reject('numeric-address',typed+b'p=(@unsigned char *)3UL;return p;}\n',narrow,same=True,raw=True,gcc_status=0)
reject('dereference',typed+b'@*p=5;return p;}\n',expr,same=True,raw=True,gcc_status=0)
reject('byte-index',typed+b'p[0@]=5;return p;}\n','byte read requires an unsigned long index',
       prior=at(1,100,'unsigned char * values may only be forwarded or used in fixed stores'),raw=True,gcc_status=0)
# Both continuation forms retain their exact first error; only the first
# true compound/if/loop-body statement can take the pointer effect.
reject('second-list',b'void f(const char *q,unsigned char *r){unsigned char *p=r;q++,p=r@;}\n',assign,same=True,raw=True,gcc_status=0)
reject('first-list',b'void f(const char *q,unsigned char *r){unsigned char *p=r;p=r@,q++;}\n',assign,same=True,raw=True,gcc_status=0)
reject('other-step',b'void f(const unsigned char *q,unsigned char *r){unsigned char *p=r;const unsigned char *s=q;s+=1,p=r@;}\n',assign,same=True,raw=True,gcc_status=0)
reject('for-initializer',typed+b'for(p=r@;0;){} return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('for-update',typed+b'for(;0;p=r@){} return p;}\n',assign,same=True,raw=True,gcc_status=0)
admit('while-body',{'unit.c':typed+b'while(0) p=r;return p;}\n'},prior=at(1,111))
admit('if-else',{'unit.c':typed+b'if(!p) p=r;else p=q;return p;}\n'},prior=at(1,109))
reject('missing-semicolon',typed+b'p=r @return p;}\n',assign,same=True,raw=True,gcc_status=1)
reject('eof',typed+b'p=r@','unclosed function body',same=True,raw=True,gcc_status=1)
reject('pending-self',b'void f(unsigned char *q){unsigned char *p = (@p=q);}\n','mutable byte local cannot read its own initializer',same=True,raw=True,gcc_status=0)
reject('late',b'unsigned char *f(unsigned char *q){unsigned char *p=q;p=@late();return p;}\nunsigned char *late(void);\n','pointer result requires a visible function declaration',same=True,raw=True,gcc_status=1)
reject('unknown-rhs',typed+b'p=@ghost;return p;}\n','unknown variable',same=True,raw=True,gcc_status=1)
reject('void-rhs',b'void g(void);void f(unsigned char *q){unsigned char *p=q;p=g()@;}\n',assign,same=True,raw=True,gcc_status=1)
reject('missing-arg-tail',called+b'p=g(p@; return p;}\n','expected ) after arguments',same=True,raw=True,gcc_status=1)
reject('later-lex-sticky',typed+b'p=r;return p;}\n@float bad;\n',grammar,same=True,raw=True,gcc_status=0)
admit('shadow-integer',{'unit.c':b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q;{int p=2;p=3;}return p;}\n'},unchanged=True)
admit('already-moving',{'unit.c':b'void f(const char *q,const unsigned char *r){const unsigned char *s=r;q++;s+=1;}\n'},unchanged=True)
admit('already-moving-list',{'unit.c':b'void f(const char *q,const char *s){q++,s++;}\n'},unchanged=True)
admit('closed-copy-still',{'unit.c':b'void f(const unsigned char *r){unsigned long u;__builtin_memcpy(&u,r,8);}\n'},unchanged=True)
admit('unsigned-fit',{'unit.c':b'void f(void){unsigned long z=0;z=23UL;}\n'},unchanged=True)
admit('scope-restore',{'unit.c':b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q;{unsigned char *p=r;p=q;}return p;}\n'},prior=at(1,95))
reject('pointer-choice',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p=1?q:0@;return p;}\n',integer,same=True,raw=True,gcc_status=0)
reject('pointer-offset',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p=r+1u@;return p;}\n',integer,same=True,raw=True,gcc_status=0)
reject('float-before',b'@float bad;\nunsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p=r;return p;}\n',grammar,same=True,raw=True,gcc_status=0)
reject('unknown-target',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; @ghost=r;return p;}\n','unknown variable',same=True,raw=True,gcc_status=1)
reject('update-compound',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p+=1u@;return p;}\n',assign,same=True,raw=True,gcc_status=0)
reject('update-postfix',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p@++;return p;}\n','increment needs a writable scalar lvalue',same=True,raw=True,gcc_status=0)
admit('else-standalone',{'unit.c':b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; if (!p) return r; else p=r;return p;}\n'},prior=at(1,99))
reject('shadow-scalar-to-pointer',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; {unsigned int p=1; p=r@;}return p;}\n',integer,same=True,raw=True,gcc_status=1)
admit('active-body',{'unit.c':b'unsigned char *f(int a,unsigned char *q,unsigned char *r){unsigned char *p=q;for (;a;) {p=r;break;}return p;}\n'},prior=at(1,92))
reject('parameter-result',b'void f(unsigned char *q, unsigned char *r){q = r@;}\n',assign,same=True,raw=True,gcc_status=0)
admit('macro-head',{'unit.c':b'#define TARGET p\nunsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; TARGET=r;return p;}\n'},prior=at(2,81))
admit('raw-typedef',{'unit.c':b'typedef unsigned char u8;\nunsigned char *f(unsigned char *q,unsigned char *r){u8 *p=q;p=r;return p;}\n'},prior=at(2,64))
reject('closed-rhs-unknown',b'unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; (p)=@missing;return p;}\n','unknown variable',same=True,raw=True,gcc_status=1)
admit('mutable-local-crossing',{'unit.c':b'void f(unsigned char *q){unsigned char *p=q;p=q;}\n'},prior=at(1,48))
admit('quoted-crlf',{'unit.c':b'#include "local/direct.h"\r\n',
                     'local/direct.h':b'\r\n'+direct.replace(b'\n',b'\r\n')},
      prior=at(2,102,file='local/direct.h'),origin=(b'p=r;','local/direct.h',2,99))
assert all(blobs[x]==blobs['direct'] for x in ('quoted-crlf','macro-head','raw-typedef','group-source'))
def machine(name):
    raw,sections,syms,rels=read_et_rel(out/name/'unit.o')
    by={s['name']:s for s in sections}
    ts=by['.text'];txt=section_bytes(raw,ts)
    funcs={s['name']:s for s in syms if s['type']==2 and s['section']==ts['index']}
    rel32=lambda off:int.from_bytes(txt[off:off+4],'little',signed=True)
    store=lambda d:b'\x48\x89\x85'+d.to_bytes(4,'little',signed=True)
    load=lambda d:b'\x48\x8b\x85'+d.to_bytes(4,'little',signed=True)
    def extent(f):
        f=funcs[f];return f['value'],f['value']+f['size']
    def hits(fragment,f):
        begin,end=extent(f)
        return [k for k in range(begin,end-len(fragment)+1) if txt.startswith(fragment,k)]
    def branches(op,f):
        return [(i,i+6+rel32(i+2)) for i in hits(bytes([0x0f,op]),f)]
    def calls_in(f,which):
        begin,end=extent(f);result=[]
        for off,info,addend in rels:
            sym=syms[info>>32]
            if begin<off<end and sym['name']==which:
                assert info&0xffffffff==4 and addend==-4 and sym['bind']==1
                assert txt[off-1:off+4]==b'\xe8'+b'\0'*4
                result.append(off-1)
        return result
    if name=='pressure':
        info={}
        for f,to in (('copy_assign',-24),('far_assign',-200)):
            init,assign=hits(store(to),f);base,end=extent(f)
            assert txt[assign-7:assign]==load(-16) and txt[assign+7:assign+14]==load(to)
            assert txt[assign+14:end]==b'\xc9\xc3\x0f\x0b'
            assert not any(base<off<end for off,_,_ in rels)
            info[f]=dict(home=to,store=assign,bytes=store(to).hex(),priorStore=init)
        for f,to,observes,count in (('call_assign',-32,0,2),('shadow_assign',-48,2,2),('two_assignments',-40,1,3)):
            c,=calls_in(f,'select_byte')
            o=calls_in(f,'observe_byte')
            updates=hits(store(to),f)
            assert len(o)==observes and len(updates)==count and updates[-1]==c+5
            assert all(off>c+5 for off in o)
            info[f]=dict(home=to,call=c,store=c+5,bytes=store(to).hex(),observes=o)
        assert len(rels)==6
        js,target=branches(0x84,'call_assign')[0]
        assert js<info['call_assign']['call'] and target==info['call_assign']['store']+7
        assert txt[target:target+7]==load(-32)
        select=info['shadow_assign'];before,after=select['observes']
        assert hits(load(-48), 'shadow_assign') and hits(load(-40),'shadow_assign')
        assert txt[after+5:after+12]==load(-40)
        return info

    f='watch_page';beg,end=extent(f)
    assert all(beg<off<end for off,_,_ in rels) and len(rels)==7
    ja,en=calls_in(f,'page');ready,=calls_in(f,'ready')
    j0,j1=branches(0x85,f)
    init,assign=hits(store(-56),f)
    assert ja<init<j0[0]<en<assign==en+5<j1[0]<ready
    cmp=b'\x48\x83\x7d\xc8\0'
    assert j0[1]==assign+7==j1[0]-len(cmp)
    assert j0[0]-len(cmp)==init+7
    for j,_ in (j0,j1):assert txt[j-len(cmp):j]==cmp
    assert txt[j1[0]+6:j1[1]]==b'\xb8'+b'\0'*4+b'\xc9\xc3'
    assert j1[1]<ready and txt[j1[1]+4:j1[1]+11]==load(-56)
    literal={};private=Counter()
    data=section_bytes(raw,by['.rodata'])
    assert data==b'en\0ja\0'
    for off,info,addend in rels:
        sym=syms[info>>32]
        assert txt[off:off+4]==b'\0'*4
        ty=info&0xffffffff
        if ty==4: continue
        assert ty==2 and sym['bind']==0
        if sym['section']==by['.rodata']['index']:
            assert sym['type']==3 and txt[off-3:off]==b'\x48\x8d\x05'
            literal[data[addend+4:addend+7]]=off
        else:
            assert sym['section']==by['.data']['index'] and sym['name']=='ja' and addend==-4
            private[txt[off-2:off].hex()]+=1
    assert private==Counter({'8d15':1,'8b05':1}) and set(literal)=={b'ja\0',b'en\0'}
    assert literal[b'ja\0']<ja and j0[0]<literal[b'en\0']<en
    # Both direct page calls use only the existing name, exact literal,
    # and the same word-out home. The old call helper balances each
    # reservation via its argument pops; no target address spill.
    en_setup=bytes.fromhex('4883ec18')+load(-16)+bytes.fromhex('48890424488d05')+b'\0'*4
    en_setup+=bytes.fromhex('4889442408488d85')+(-48).to_bytes(4,'little',signed=True)
    en_setup+=bytes.fromhex('48894424105f5e5a')
    assert txt[j0[0]+6:en]==en_setup
    lower=funcs['lower'];assert lower['bind']==0
    assert any(txt[k]==0xe8 and k+5+rel32(k+1)==lower['value'] for k in range(ready+5,end-4))
    return dict(home=-56,initialStore=init,englishCall=en,store=assign,storeBytes=store(-56).hex(),
                firstJump=j0,nextJump=j1,pageCalls=[ja,en],ready=ready)

decoded={name:machine(name) for name in ('word-route','pressure')}
driver=here/'pointer_assign_driver.c'
high_driver=here/'pointer_assign_high_driver.c'
want=b'routes=780 found=520 none=260 identity=257 j=520 en=520 ready=520 select=771 high32=1\n'
want_high=b'mapped=0000000100000000 copies=7 selected=3 skipped=1\n'
write(out,{'expected.stdout':want,'expected-high.stdout':want_high,'reference-root.txt':str(oracle).encode()+b'\n'})
for opt in (0,2):
    run([*ref,f'-O{opt}','-fPIE','-c',driver,'-o',f'driver{opt}.o'])
    run([*ref,f'-O{opt}','-mcmodel=large','-fPIC','-c',high_driver,'-o',f'high{opt}.o'])
readelf=oracle/'usr/bin/readelf'
def etype(n):
    hdr=read(out,n)[:20]
    assert hdr[:6]==bytes.fromhex('7f454c460201') and hdr[18:20]==b'\x3e\x00'
    return int.from_bytes(hdr[16:18],'little')
def high_type(exe):
    import re
    assert etype(exe)==2 and (out/exe).stat().st_size<128*1024
    elf=run([readelf,'-W','-h','-l','-S','-d',exe]).stdout
    assert re.search(rb'\.proof_high\s+PROGBITS\s+0*100000000\s+[0-9a-f]+\s+0*30\s+',elf),elf
    assert re.search(rb'LOAD\s+0x[0-9a-f]+\s+0x0*100000000\s+0x0*100000000\s+0x0*30\s+0x0*30\s+RW\s+',elf),elf
    assert b'TEXTREL' not in elf and re.search(rb'GNU_STACK .* RW\s+',elf),elf
    write(out,{exe+'.elf':elf})

links=[];hardening=['-Wl,-z,text'];styles={'pie':['-pie'],'no-pie':['-static','-no-pie']}
def link(label,left,right,opt,pie,*,variant='word-route',args=(),status=0,worker=False):
    exe='ref-'+label
    run([*ref,*styles[pie],*hardening,out/f'driver{opt}.o',out/variant/left,out/'pressure'/right,'-o',exe])
    assert etype(exe)==(3 if pie=='pie' else 2)
    r=run([out/exe,*args],status=status)
    assert not r.stderr and r.stdout==(b'' if status else want),(label,r)
    write(out,{exe+'.stdout':r.stdout})
    if worker:
        links.append(dict(names=[variant,'pressure'],parts=[left,right],
                          driver=opt,pie=pie,status=status,args=list(args)))

modes=('unit.o','gcc0.o','gcc2.o')
for l,r,opt,pie in product(modes,modes,(0,2),styles):
    link(f'{l}-{r}-o{opt}-{pie}',l,r,opt,pie,
         worker=(l=='unit.o' or r=='unit.o') and opt==2)
link('changed','unit.o','unit.o',2,'pie',variant='edited',args=('edited',),worker=True)
link('wrong-tag','unit.o','unit.o',2,'no-pie',variant='edited',status=21,worker=True)
# True fixed-width discriminator: ordinary actual typed address from a
# small section in an ELF EXEC with normal startup, not host page tricks.
placement='-Wl,--section-start=.proof_high=0x100000000'
def link_high(label,obj,opt,*,status=0,worker=False):
    exe='high-'+label
    run([*ref,*styles['no-pie'],*hardening,placement,out/f'high{opt}.o',obj,'-o',exe])
    high_type(exe)
    r=run([out/exe],status=status)
    assert not r.stderr and r.stdout==(b'' if status else want_high),(label,r)
    write(out,{exe+'.stdout':r.stdout})
    if worker:
        links.append(dict(names=['pressure'],parts=['unit.o'],driver=opt,
                          pie='no-pie',status=0,args=[],high=True))
for obj,opt in product(modes,(0,2)):
    link_high(f'{obj}-d{opt}',out/'pressure'/obj,opt,worker=obj=='unit.o')

san=out/'source-ubsan'
wrong_store=unit.replace(b'p = page(name, "en", &n)',b'(void)page(name, "en", &n)',1)
select_line=b'  if (gate) p=select_byte(p,key);'
wrong_order=pressure.replace(select_line,b'  if (gate) { p=select_byte(p,key); p=select_byte(p,key); }',1)
assert wrong_store!=unit and wrong_order!=pressure
write(san,{'unit.c':unit,'pressure.c':pressure,'wrong-store.c':wrong_store,'wrong-order.c':wrong_order,**opts})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','pressure.c',driver,'-o','checked'],san)
assert run([san/'checked'],san).stdout==want
for name,left,right,status in (('wrong-store','wrong-store','pressure',21),('wrong-order','unit','wrong-order',75)):
    run([*ref,'-O2',left+'.c',right+'.c',driver,'-o',name],san)
    r=run([san/name],san,status=status)
    assert not r.stdout and not r.stderr

fixture=out/'make'
write(fixture,{'unit.c':unit,'pressure.c':pressure,'control.c':control,**opts,
               'driver.o':read(out,'driver2.o'),
               'Makefile':b'''app: unit.o pressure.o control.o driver.o
	$(LINKER) $(REF_FLAGS) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d pressure.d control.d
'''})
for name in ('unit.c','pressure.c','control.c','driver.o','local/word.h','local/observe.h'):
    os.utime(fixture/name,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
assert run([fixture/'app'],fixture).stdout==want
products=('app','unit.o','pressure.o','control.o','driver.o')
make_dep=b'unit.o: unit.c local/word.h local/observe.h\n'
for epoch,edit in ((1700000001,True),(1700000003,False)):
    for n in products:os.utime(fixture/n,(epoch,epoch))
    run([*make_run,'-q','app'],fixture)
    write(fixture,{'local/observe.h':(edited if edit else opts)['local/observe.h']})
    os.utime(fixture/'local/observe.h',(epoch+1,epoch+1))
    run([*make_run,'-q','app'],fixture,status=1)
    run([*make_run,'app'],fixture);run([*make_run,'-q','app'],fixture)
    actual=run([fixture/'app',*(['edited'] if edit else [])],fixture)
    assert actual.stdout==want and not actual.stderr
    assert {n for n in products if (fixture/n).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
    assert read(fixture,'unit.o')==blobs['edited' if edit else 'word-route']
    assert read(fixture,'unit.d')==make_dep and read(fixture,'local/word.h')==word
    assert read(fixture,'pressure.o')==blobs['pressure'] and read(fixture,'control.o')==hold
record=dict(fixtures=len(rows),rejects=sum('error' in r for r in rows),tokens=pp_counts['word-route'],
    untouchedWordHeader=digest(word),wordsOfFirst='20:52',mixedNativeLinks=36,nativeElfTypes={'dyn':18,'exec':18},
    mappedHighLinks=6,wrongStoreExit=21,wrongOrderExit=75,workerLinks=len(links),
    selectiveMake=True,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),highRuntime=want_high.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
