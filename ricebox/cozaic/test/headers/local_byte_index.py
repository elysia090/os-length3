#!/usr/bin/env python3
"""Value-only unsigned-long indexing from live mutable byte locals."""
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

word_header=(here.parents[2]/'toolchain/word.h').read_bytes()
assert digest(word_header)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
otter=(here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
words=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
       b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+
       b''.join(otter[34:38])+b'\n'+b''.join(otter[191:209])+
       b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert digest(words)=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
# Four genuine Otter setup/fallback lines; the if consumers and in-memory
# page peer are authored. The original full loop still needs unsigned-long ++.
unit=(br'''#include "local/word.h"
#include "local/observe.h"
static int ja;
u8 *page(const char *, const char *, u64 *);

u32 inspect_page(int mode, const char *name, const u8 *src, u32 count, u64 i, u64 e) {
  ja = mode;
'''+b''.join(otter[192:196])+br'''  lower(p, src, count);
  u32 result = 0;
  if (e < n && p[e] != '\n') result = 1u + p[e];
  if (e - i > 2 && p[i] == '>' && p[i + 1] == ' ') result += 512u;
  return result + OBSERVE_DELTA;
}
''')
pressure=br'''typedef unsigned char u8;
typedef unsigned long u64;
u64 choose_wide(u64);
u64 inspect(u8 *seed,u64 e) {
    u8 *p=seed;
    return p[e];
}
int promoted(u8 *seed,u64 e) {
    u8 *p=seed;
    return p[e]-1 < 0;
}
u64 index_effect(u8 *seed,u64 e) {
    u8 *p=seed;
    return p[choose_wide(e)];
}
int lazy_index(u8 *seed,u64 e,u64 n) {
    u8 *p=seed;
    return e<n && p[choose_wide(e)]!='\n';
}
u64 rebound_index(u8 *initial,u8 *another,u64 e) {
    u8 *p=initial;
    p=another;
    return p[e];
}
u64 shadow_index(u8 *first,u8 *second,u64 e) {
    u8 *p=first;
    u64 acc=p[e];
    {
        u8 *p=second;
        acc=3UL*acc+p[e];
    }
    return 5UL*acc+p[e];
}
'''
# Compile and inspect only, never execute with a small or split allocation.
high_index=br'''unsigned long compile_only(unsigned char *seed) {
    unsigned char *p=seed;
    return p[0x100000000UL];
}
'''
control=br'''#include "local/word.h"
unsigned long borrowed(const unsigned char *q,unsigned i) {
    return q[i];
}
unsigned known_array(unsigned i) {
    unsigned p[2];
    p[0u]=7u; p[1u]=19u;
    return p[i];
}
unsigned char *keep_move(unsigned char *q,unsigned char *r,const unsigned char *s,unsigned n) {
    unsigned char *p=q;
    p=r;
    lower(p,s,n);
    return p;
}
'''
assert otter[27] in unit
opts={'local/word.h':word_header,'local/observe.h':b'#define OBSERVE_DELTA 0u\n'}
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

width='byte read requires an unsigned long index'
word='64-bit integer operation outside scalar transport'
assign='assignment needs a writable lvalue'
change='increment needs a writable scalar lvalue'
keyword='C keyword outside the implemented grammar'
def at(line,col,why=integer,file='unit.c'):
    return f'{file}:{line}:{col}: error: {why}\n'.encode()
def from_marker(text,why=integer,*,added_lines=0,file='unit.c'):
    ix=text.index(b'@')
    return at(text.count(b'\n',0,ix)+1+added_lines,ix-text.rfind(b'\n',0,ix),why,file)
def label(text,token,delta=0):
    assert text.count(token)==1,(token,text)
    i=text.index(token)+delta
    return text[:i]+b'@'+text[i:]
def publish(name,text,old_marker,**opts):
    assert old_marker.replace(b'@',b'')==text
    admit(name,{'unit.c':text},prior=from_marker(old_marker),**opts)

admit('control',{'unit.c':control,'local/word.h':word_header},unchanged=True)
hold=blobs['control']
setup=b"e < n && p[e] != '\\n'"
unit_previous=from_marker(label(unit,setup,10))
admit('word-route',{'unit.c':unit,**opts},prior=unit_previous,ref_obj=True,
      origin=(setup,'unit.c',14,7))
admit('edited',{'unit.c':unit,**edited},prior=unit_previous,ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=at(6,13),ref_obj=True)
publish('high-index-compile-only',high_index,label(high_index,b'[0x100000000UL]'))
assert pp_counts['word-route']>874

actual=label(words,b'(const char *)p',1)
assert actual.count(b'(@const char *)p')==1
reject('words-of',actual,'const-qualified automatic/parameter types outside subset',prior=at(17,22),raw=True,gcc_status=0)
reject('words-crlf',actual,'const-qualified automatic/parameter types outside subset',prior=at(18,22,file='bad.h'),mapped=True,gcc_status=0)
prior_if=words.replace(b'  if (!p) p = page',b'  if (!0) p = page',1)
assert digest(prior_if)=='1a65ccc0ea0d42bdab0a2c151d2e7d2ab14d2505ec753647f1e70ce29530df98'
reject('prior-if-derivative',label(prior_if,b'(const char *)p',1),'const-qualified automatic/parameter types outside subset',prior=at(17,22),raw=True,gcc_status=0)
site=b'p = page(name, "en", &n)'
projected=words.replace(site,b'n = n + 0'.ljust(len(site)),1)
assert digest(projected)=='29b39c821b5b22c49f496dac5b921a483c6e78dfd026d26be26d7c982acad08e'
reject('previous-diagnostic-derivative',label(projected,b'(const char *)p',1),'const-qualified automatic/parameter types outside subset',prior=at(17,22),raw=True,gcc_status=0)

base=b'unsigned long f(unsigned char *q,unsigned long i){unsigned char *p=q; '
rbase=base+b'return '
typed=rbase+b'p[i];}\n'
publish('direct',typed,rbase+b'p@[i];}\n')
macro=b'#define BASE p\n'+rbase+b'BASE[i];}\n'
publish('macro-base',macro,label(macro,b'[i]'))
quoted={'unit.c':b'#include "local/read.h"\r\n',
        'local/read.h':b'\r\n'+typed.replace(b'\n',b'\r\n')}
admit('quoted-crlf',quoted,prior=from_marker(label(typed,b'[i]'),added_lines=1,file='local/read.h'),
      origin=(b'p[i]', 'local/read.h',2,len(rbase)+1))
assert blobs['direct']==blobs['macro-base']==blobs['quoted-crlf']
admit('old-array-shadow',{'unit.c':b'unsigned long f(unsigned char *q,unsigned i){unsigned char *p=q;'
                                  b'{unsigned p[2];p[0u]=5;p[1u]=7;return p[i];}}\n'},unchanged=True)
admit('old-formal-index',{'unit.c':b'unsigned long f(const unsigned char *p,unsigned i){return p[i];}\n'},unchanged=True)
admit('old-bound-name',{'unit.c':b'unsigned char *f(unsigned char *q,unsigned char *r){'
                                b'unsigned char *p=q;p=r;return p;}\n'},unchanged=True)

def old_consumer(s,why=integer):
    return from_marker(label(s.replace(b'@',b''),b'['),why)
# Once the new local bracket is inspected, old consumer errors can
# intentionally move to the index, delimiter or precise value/write fence.
for name,body,why,gcc_status in (
    ('signed-int-literal',b'p[0@];',width,0),
    ('typical-u32',b'p[0u@];',width,0),
    ('signed-long',b'p[1L@];',width,0),
    ('unsigned-long-long',b'p[1ULL@];',width,0),
    ('pointer-index',b'p[q@];',width,1),
    ('missing-index',b'p[@];',expr,1),
    ('missing-index-name',b'p[@absent];','unknown variable',1),
    ('missing-end',b'p[i@;', 'expected ]',1),
    ('type-before-missing-end',b'p[1u@;',width,1),
    ('member-on-byte',b'p[i].@thing;', 'member access requires a pair',1),
    ('prefix-update',b'++p[i]@;',change,0),
    ('postfix-update',b'p[i]@++;',change,0),
):
    marked=rbase+body+b'}\n'
    reject(name,marked,why,prior=old_consumer(marked),raw=True,gcc_status=gcc_status)
two=rbase+b'p[i]@[i];}\n'
reject('second-bracket',two,'expected ; after return',prior=from_marker(label(two.replace(b'@',b''),b'[i][i]')),raw=True,gcc_status=1)
for name,operator in (('write',b'='),('compound',b'+=')):
    marked=base+b'p[i]'+operator+b'1@;return 0UL;}\n'
    reject(name,marked,assign,prior=old_consumer(marked,'unsigned char * values may only be forwarded or used in fixed stores'),
           raw=True,gcc_status=0)
void=b'void g(void); '+rbase+b'p[g()@];}\n'
reject('void-index',void,width,prior=old_consumer(void),raw=True,gcc_status=1)
ptrret=b'unsigned char *f(unsigned char *q,unsigned long i){unsigned char *p=q;return p[i]@;}\n'
reject('not-a-pointer-result',ptrret,'expected matching unsigned char * return value',
       prior=old_consumer(ptrret,'expected ; after return'),raw=True,gcc_status=1)
g=b'void g(unsigned char *); '+base+b'g(p[i]@);return 0UL;}\n'
reject('not-a-pointer-arg',g,'expected matching unsigned char * argument',
       prior=old_consumer(g,'expected ) after arguments'),raw=True,gcc_status=1)
# Exact retained prior test bytes, not replacements made to fit the cut.
prior_local=b'unsigned char *f(unsigned char *q){unsigned char *p=q;return p[0u@];}\n'
reject('archived-local-u32',prior_local,width,prior=at(1,63,'expected ; after return'),raw=True,gcc_status=1)
prior_write=b'typedef unsigned char u8; unsigned char *f(unsigned char *q,unsigned char *r){unsigned char *p=q; p[0@]=5;return p;}\n'
reject('archived-int-write',prior_write,width,prior=at(1,100,'unsigned char * values may only be forwarded or used in fixed stores'),
       raw=True,gcc_status=0)

for name,src,why,st in (
    ('address',rbase+b'@&p[i];}\n',expr,1),
    ('out-address',b'void sink(unsigned long *); '+base+b'sink(@&p[i]);return 0UL;}\n',
     'word out argument requires & of a mutable unsigned long local',1),
    ('group-base',rbase+b'(p)@[i];}\n',integer,0),
    ('commuted',rbase+b'i@[p];}\n','expected ; after return',0),
    ('computed',rbase+b'(p+i@)[i];}\n',integer,0),
    ('call-base',b'unsigned char *pick(void);unsigned long f(unsigned long i){return pick()@[i];}\n',integer,0),
    ('other-pointer',b'unsigned long f(const unsigned char *q,unsigned long i){const unsigned char *p=q;return p@[i];}\n',integer,0),
    ('mutable-formal',b'unsigned long f(unsigned char *p,unsigned long i){return p@[i];}\n',integer,0),
    ('old-formal-wide',b'unsigned long f(const unsigned char *p,unsigned long i){return p[i@];}\n','byte read requires an unsigned int index',0),
    ('array-index',b'unsigned long f(unsigned long i){int p[2];return p[i@];}\n',word,0),
    ('size-only',rbase+b'@sizeof(p[i]);}\n',keyword,0),
    ('volatile',b'unsigned long f(@volatile unsigned char *p,unsigned long i){return p[i];}\n',keyword,0),
    ('older-first-error',typed+b'@float later;\n',keyword,0),
    ('pending',b'unsigned long f(unsigned long i){unsigned char *p=@p[i];return 0UL;}\n',
     'mutable byte local cannot read its own initializer',1),
):
    reject(name,src,why,same=True,raw=True,gcc_status=st)
mapped=rbase+b'p[0u@];}\n'
reject('closed-crlf-wrong-index',mapped,width,
       prior=from_marker(label(mapped.replace(b'@',b''),b'['),added_lines=1,file='bad.h'),
       mapped=True,gcc_status=0)

def machine(name):
    raw,secs,syms,rels=read_et_rel(out/name/'unit.o')
    by={s['name']:s for s in secs}
    sec=by['.text']; text=section_bytes(raw,sec)
    ft={s['name']:s for s in syms if s['type']==2 and s['section']==sec['index']}
    byte=b'\x0f\xb6\x04\x02'
    disp=lambda j:j.to_bytes(4,'little',signed=True)
    base=lambda d:b'\x48\x8b\x95'+disp(d)
    index=lambda d:b'\x48\x8b\x85'+disp(d)
    delta=lambda j:int.from_bytes(text[j:j+4],'little',signed=True)
    def extent(n):
        f=ft[n];return f['value'],f['value']+f['size']
    def sites(fn,token):
        start,end=extent(fn)
        return [i for i in range(start,end-len(token)+1) if text.startswith(token,i)]
    def loads(fn,homes):
        inds=sites(fn,byte)
        assert len(inds)==len(homes)
        assert all(text[i-7:i]==base(home) for i,home in zip(inds,homes))
        return inds
    def calls(fn,name):
        start,end=extent(fn); v=[]
        for off,info,add in rels:
            sym=syms[info>>32]
            if start<off<end and sym['name']==name:
                assert info&0xffffffff==4 and add==-4 and sym['bind']==1
                assert text[off-1:off+4]==b'\xe8'+b'\0'*4
                v.append(off-1)
        return v
    if name=='high-index-compile-only':
        m,=loads('compile_only',(-16,))
        expect=b'\x48\xb8'+(1<<32).to_bytes(8,'little')
        assert text[m-17:m-7]==expect and not rels
        return dict(imm=expect.hex(),movzx=m,executed=False)
    if name=='pressure':
        view,=loads('inspect',(-24,))
        assert text[view-14:view-7]==index(-16) and text[view+4:view+6]==b'\xc9\xc3'
        # Promotion observes a signed comparison at zero. Widening the
        # direct nonnegative byte above does not need MOVSXD.
        prom,=loads('promoted',(-24,))
        setl,=sites('promoted',b'\x0f\x9c\xc0')
        assert prom<setl
        effect,=loads('index_effect',(-24,))
        call,=calls('index_effect','choose_wide')
        assert call+5==effect-7
        lazy,=loads('lazy_index',(-32,))
        lazy_call,=calls('lazy_index','choose_wide')
        assert lazy_call+5==lazy-7
        stops=[j for j in sites('lazy_index',b'\x0f\x84') if j<lazy_call and j+6+delta(j+2)>lazy+4]
        assert len(stops)==1 and len(rels)==2
        reb,=loads('rebound_index',(-32,))
        stores=sites('rebound_index',b'\x48\x89\x85'+disp(-32))
        assert len(stores)==2 and stores[-1]+7==reb-14
        shadow=loads('shadow_index',(-32,-48,-32))
        return dict(inspect=dict(index=view-14,base=view-7,movzx=view),
                    promote=setl,effectCall=call,effectMovzx=effect,
                    lazyCall=lazy_call,lazyMovzx=lazy,lazySkip=stops[0],rebound=reb,shadow=shadow)

    route=loads('inspect_page',(-64,-64,-64,-64))
    ja,en=calls('inspect_page','page')
    assert ja<en<route[0] and len(rels)==6
    lo,hi=extent('inspect_page')
    lower=ft['lower'];assert lower['bind']==0
    assert any(text[i]==0xe8 and i+5+delta(i+1)==lower['value'] for i in range(en+5,route[0]-4))
    # Existing lower has a private E8 and both page calls preserve PLT32;
    # the indexed loads never introduce data/address/helper relocations.
    assert all(lo<off<hi for off,_,_ in rels)
    assert sum((info&0xffffffff)==2 for _,info,_ in rels)==4
    return dict(byteOperands=route,pageCalls=[ja,en],localLower=lower['value'])

decoded={name:machine(name) for name in ('word-route','pressure','high-index-compile-only')}
driver=here/'local_byte_index_driver.c'
high_driver=here/'local_byte_index_high_driver.c'
want=b'routes=2340 found=1560 missing=780 ja=1560 en=1560 all_bytes=2048 selected=2048 skipped=2048 effects=4096\n'
want_high=b'mapped=0000000100000000 valid_indices=0..3 effects=1 skipped=1\n'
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
value_root=b'    return p[e];'
# Model an incorrect sign interpretation with defined unsigned
# subtraction, not an implementation-defined narrowing cast.
wrong_sign=pressure.replace(value_root,b'    u64 v=p[e];return v<128UL?v:v-256UL;',1)
call_root=b'    return p[choose_wide(e)];'
wrong_effect=pressure.replace(call_root,b'    u64 j=choose_wide(e); j=choose_wide(j); return p[j];',1)
assert wrong_sign!=pressure and wrong_effect!=pressure
write(san,{'unit.c':unit,'pressure.c':pressure,'wrong-sign.c':wrong_sign,'wrong-effect.c':wrong_effect,**opts})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','pressure.c',driver,'-o','checked'],san)
assert run([san/'checked'],san).stdout==want
# The reentrant oracle observes sign corruption on its own high byte first.
for name,status in (('wrong-sign',65),('wrong-effect',64)):
    run([*ref,'-O2','unit.c',name+'.c',driver,'-o',name],san)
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
    assert read(fixture,'unit.d')==make_dep and read(fixture,'local/word.h')==word_header
    assert read(fixture,'pressure.o')==blobs['pressure'] and read(fixture,'control.o')==hold
record=dict(fixtures=len(rows),rejects=sum('error' in r for r in rows),tokens=pp_counts['word-route'],
    untouchedWordHeader=digest(word_header),wordsOfFirst='20:52',mixedNativeLinks=36,nativeElfTypes={'dyn':18,'exec':18},
    mappedHighLinks=6,wrongSignExit=65,wrongEffectExit=64,workerLinks=len(links),
    selectiveMake=True,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),highRuntime=want_high.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
