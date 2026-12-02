#!/usr/bin/env python3
"""Closed mutable local null tests, exact predecessor fences, and typed ELF."""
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
#include "local/observe.h"
static int ja;
u8 *page(const char *, const char *, u64 *);
int lhs(u32);
int rhs(u64);
void ready(u8 *, u64, u64);

u32 watch_page(int mode, const char *name, const u8 *src, u32 count, u32 key, u64 tag) {
  ja = mode;
  u64 n = 0;
  u8 *p = ja ? page(name, "ja", &n) : 0;
  if (!p) {
    if (lhs(key) && rhs(n)) return 103u + OBSERVE_DELTA;
    return 101u + OBSERVE_DELTA;
  } else {
    ready(p, n, tag);
    lower(p, src, count);
  }
  return 109u + OBSERVE_DELTA;
}
'''
pressure=br'''typedef unsigned char u8;
typedef unsigned int u32;

u32 tiny_if(u8 *addr) {
  u8 *p = addr;
  if (!p) return 11u;
  return 31u;
}

u32 edge8(u8 *addr) {
  u32 pad[28];
  u8 *p = addr;
  if (!p) return 17u;
  else return 37u;
}

u32 edge32(u8 *addr) {
  u32 pad[30];
  u8 *p = addr;
  if (!p) return 19u;
  else return 39u;
}

u32 else_if_home(u32 mode,u8 *addr,u8 *other) {
  u8 *p = addr;
  if (mode) return 25u;
  else {
    u8 *p = other;
    if (!p) return 29u;
    else return 41u;
  }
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
assert b''.join(otter[192:194])+b'  if (!p)' in unit and otter[27] in unit
assert digest(unit)=='66e31662d5d9c40c315c1c5e4a6de11bb372af59496a3d913a96114677ea763c'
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
def at(line,col,reason=integer,file='unit.c'):
    return f'{file}:{line}:{col}: error: {reason}\n'.encode()
def old_at(marked,reason=integer,*,skip_lines=0,file='unit.c'):
    ix=marked.index(b'@')
    return at(marked.count(b'\n',0,ix)+1+skip_lines,
              ix-marked.rfind(b'\n',0,ix),reason,file)

admit('control',{'unit.c':control,'local/word.h':word},unchanged=True)
hold=blobs['control']
admit('word-route',{'unit.c':unit,**opts},prior=at(13,9),ref_obj=True,
      origin=(b'if (!p) {','unit.c',13,3))
admit('edited',{'unit.c':unit,**edited},prior=at(13,9),ref_obj=True)
admit('pressure',{'unit.c':pressure},prior=at(6,9),ref_obj=True)
assert pp_counts['word-route']==1026 and pp_counts['pressure']==152

pre=b'unsigned int f(unsigned char *q) { unsigned char *p=q; '
direct=pre+b'if (!p@) return 1u; return 2u; }\n'
admit('direct',{'unit.c':direct.replace(b'@',b'')},prior=old_at(direct))
admit('quoted-crlf',{'unit.c':b'#include "local/cond.h"\r\n',
                     'local/cond.h':b'\r\n'+direct.replace(b'@',b'').replace(b'\n',b'\r\n')},
      prior=old_at(direct,skip_lines=1,file='local/cond.h'),origin=(b'if (!p)','local/cond.h',2,56))
else_if=(b'unsigned int f(unsigned int a,unsigned char *q){unsigned char *s=q;'
         b'if(a)return 3u;else if(!s@)return 5u;else return 7u;}\n')
admit('else-if',{'unit.c':else_if.replace(b'@',b'')},prior=old_at(else_if))
macro=b'#define VIEW p\n'+pre+b'if (!VIEW@) return 1u; return 2u; }\n'
admit('expanded-name',{'unit.c':macro.replace(b'@',b'')},prior=old_at(macro))
assert blobs['direct']==blobs['quoted-crlf']==blobs['expanded-name']

# pointer_assign.py separately archives the exact newer :12:35
# failures on both of these bodies against the immediate predecessor.
assert words.count(b'p[e]')==1
reject('actual-words-of',words.replace(b'(const char *)p',b'(@const char *)p',1),'const-qualified automatic/parameter types outside subset',
       prior=at(12,9),raw=True,gcc_status=0)
next_only=words.replace(b'  if (!p) p = page',b'  if (!0) p = page',1)
reject('diagnostic-only-next-assignment',next_only.replace(b'(const char *)p',b'(@const char *)p',1),'const-qualified automatic/parameter types outside subset',
       prior=at(12,35,assign),raw=True,gcc_status=0)
for label,s,why,g in (
    ('whole-parenthesized',pre+b'if ((!p@)) return 1u; return 2u; }\n',integer,0),
    ('parenthesized-operand',pre+b'if (!(p)@) return 1u; return 2u; }\n',integer,0),
    ('bare-pointer',pre+b'if (p@) return 1u; return 2u; }\n',integer,0),
    ('double-negation',pre+b'if (!!p@) return 1u; return 2u; }\n',integer,0),
    ('and-left',pre+b'if (!p @&& 1) return 1u; return 2u; }\n',integer,0),
    ('or-left',pre+b'if (!p @|| 0) return 1u; return 2u; }\n',integer,0),
    ('and-right',pre+b'if (1 && !p@) return 1u; return 2u; }\n',integer,0),
    ('or-right',pre+b'if (0 || !p@) return 1u; return 2u; }\n',integer,0),
    ('formal-pointer',pre+b'if (!q@) return 1u; return 2u; }\n',integer,0),
    ('const-local',b'unsigned int f(const unsigned char *q){const unsigned char *p=q;if(!p@)return 1u;return 0u;}\n',integer,0),
    ('unknown-binding',pre+b'if (!@unknown) return 1u; return 2u; }\n','unknown variable',1),
    ('call-not-local',b'unsigned char *get(void);int f(void){if(!get()@)return 1;return 2;}\n',integer,0),
    ('return',pre+b'return !p@; }\n',integer,0),
    ('if-missing-close',pre+b'if (!p @{ return 1u; } return 2u; }\n',integer,1),
    ('while-control',pre+b'while(!p@)return 1u;return 2u;}\n',integer,0),
    ('for-control',pre+b'for (;!p@;)return 1u;return 2u;}\n',integer,0),
    ('comparison',pre+b'if (p==0@)return 1u;return 2u;}\n',integer,0),
    ('argument',b'unsigned int sink(int); '+pre+b'return sink(!p@); }\n',integer,0),
    ('conditional-control',pre+b'return !p @? 1u : 2u; }\n',integer,0),
    ('prefix-sticky',pre+b'if (!p) return 1u; return 2u; }\n@float bad;\n',
        'C keyword outside the implemented grammar',0),
    ('initializer-pending',b'void f(unsigned char *q){{unsigned char *q=0 ? @q : 0;}}\n',
        'mutable byte local cannot read its own initializer',0),
):
    reject(label,s,why,same=True,raw=True,gcc_status=g)
reject('crlf-remains-closed',pre+b'if (!p @&& 1) return 1u; return 2u; }\n',integer,
       same=True,mapped=True,gcc_status=0)

def machine(name):
    raw,sec,syms,rels=read_et_rel(out/name/'unit.o')
    by={s['name']:s for s in sec}
    ts=by['.text'];txt=section_bytes(raw,ts)
    fs={s['name']:s for s in syms if s['type']==2 and s['section']==ts['index']}
    rel32=lambda off:int.from_bytes(txt[off:off+4],'little',signed=True)

    def check(fn,disp,then=None,otherwise=None):
        sym=fs[fn];beg,end=sym['value'],sym['value']+sym['size']
        assert sym['bind']==1
        narrow=-128<=disp<0
        cmp=bytes.fromhex('48837d' if narrow else '4883bd')+disp.to_bytes(1 if narrow else 4,'little',signed=True)+b'\0'
        pair=cmp+bytes.fromhex('0f85')
        assert txt[beg:end].count(pair)==1
        start=txt.index(pair,beg,end);jne=start+len(cmp)
        tail=jne+6;skip=tail+rel32(jne+2)
        assert beg<start<tail<skip<end
        # Immediately follows one initialized full-width store to this
        # exact home, not a value materialization or a pointee access.
        assert txt[start-7:start]==bytes.fromhex('488985')+disp.to_bytes(4,'little',signed=True)
        if then is not None:
            def answer(n):
                return b'\xb8'+n.to_bytes(4,'little')+b'\xc9\xc3'
            assert txt[tail:tail+7]==answer(then)
            assert txt[skip:skip+7]==answer(otherwise)
        return dict(disp=disp,bytes=cmp.hex(),cmp=start,jne=jne,then=tail,otherwise=skip)
    if name=='pressure':
        assert not rels
        return {f:check(f,d,t,e) for f,d,t,e in (
            ('tiny_if',-16,11,31),('edge8',-128,17,37),('edge32',-136,19,39),('else_if_home',-40,29,41))}
    result=check('watch_page',-56);otherwise=result['otherwise']
    f=fs['watch_page'];beg,end=f['value'],f['value']+f['size']
    assert txt[otherwise:otherwise+4]==bytes.fromhex('4883ec18')
    calls=Counter();sites={};private=Counter();literal=0
    for off,i,addend in rels:
        ty=i&0xffffffff;sym=syms[i>>32]
        assert beg<=off<end and txt[off:off+4]==b'\0'*4 and addend==-4
        if ty==4:
            assert sym['bind']==1 and txt[off-1]==0xe8
            calls[sym['name']]+=1;sites[sym['name']]=off-1
        elif sym['section']==by['.rodata']['index']:
            assert ty==2 and sym['bind']==0 and sym['type']==3 and txt[off-3:off]==bytes.fromhex('488d05')
            literal+=1
        else:
            assert ty==2 and sym['bind']==0 and sym['type']==1 and sym['name']=='ja'
            assert sym['section']==by['.data']['index']
            private[txt[off-2:off].hex()]+=1
    assert private==Counter({'8d15':1,'8b05':1})
    assert literal==1 and section_bytes(raw,by['.rodata'])==b'ja\0'
    assert calls==Counter({'page':1,'lhs':1,'rhs':1,'ready':1})
    lhs_return=sites['lhs']+5
    assert txt[lhs_return:lhs_return+4]==bytes.fromhex('85c00f84')
    rhs_skip=lhs_return+8+rel32(lhs_return+4)
    assert (sites['page']<result['cmp']<result['then']<sites['lhs']<sites['rhs']<
            rhs_skip<otherwise<sites['ready']<end)
    assert txt[rhs_skip:rhs_skip+5]==bytes.fromhex('b800000000')
    lower=fs['lower'];assert lower['bind']==0
    assert any(txt[j]==0xe8 and j not in sites.values() and j+5+rel32(j+1)==lower['value']
               for j in range(sites['ready']+5,end-4))
    return dict(**result,relocations=dict(calls),rhsShortTarget=rhs_skip)

decoded={name:machine(name) for name in ('word-route','pressure')}
driver=here/'pointer_if_driver.c'
high_driver=here/'pointer_if_high_driver.c'
want=b'lower=130 nil=128 identity=257 page=194 lhs=128 rhs=64 high32=1\n'
want_high=b'mapped=0000000100000000 live=9 null=4\n'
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
width_variant=pressure.replace(b'if (!p)',b'if (!(unsigned int)(unsigned long)p)')
demand_variant=unit.replace(b'lhs(key) && rhs(n)',b'(lhs(key), rhs(n))')
assert width_variant!=pressure and demand_variant!=unit
write(san,{'unit.c':unit,'pressure.c':pressure,'wrong-width.c':width_variant,'wrong-demand.c':demand_variant,**opts})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','pressure.c',driver,'-o','checked'],san)
assert run([san/'checked'],san).stdout==want
run([*ref,'-O2','-fPIE','-c','wrong-width.c','-o','wrong-width.o'],san)
link_high('wrong-width',san/'wrong-width.o',2,status=73)
run([*ref,'-O0','wrong-demand.c','pressure.c',driver,'-o','wrong-demand'],san)
assert not run([san/'wrong-demand'],san,status=93).stdout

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
    mappedHighLinks=6,wrongWidthExit=73,wrongDemandExit=93,workerLinks=len(links),
    selectiveMake=True,sourceUbTrap=True,objects={k:digest(v) for k,v in blobs.items()},
    runtime=want.decode().strip(),highRuntime=want_high.decode().strip(),decoded=decoded)
for n,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{n+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
