#!/usr/bin/env python3
"""A bare discarded unsigned-long increment through the existing fixed home."""
import argparse
import words_frontier as frontier
from hashlib import sha256
from itertools import product
import json
import os
import re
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
     '-Wno-unused-but-set-variable','-Wno-unused-but-set-parameter','-Wno-parentheses','-Wno-unused-value']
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
original=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
          b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+
          b''.join(otter[34:38])+b'\n'+b''.join(otter[191:209])+
          b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert digest(original)=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
scan=b''.join(otter[198:200])
assert scan==b"    u64 e = i;\n    while (e < n && p[e] != '\\n') e++;\n"
# The original loop and four JA/EN setup lines are unchanged. Lower and
# its separately typed, padded, in-memory consumer are authored here.
unit=(br'''#include "local/word.h"
#include "local/observe.h"
static int ja;
u8 *page(const char *, const char *, u64 *);
u64 scan_page(int mode, const char *name, const u8 *src, u32 count, u64 i) {
  ja = mode;
'''+b''.join(otter[192:196])+b'  lower(p, src, count);\n'+scan+
      b'  return e + OBSERVE_DELTA;\n}\n')
options={'local/word.h':word,'local/observe.h':b'#define OBSERVE_DELTA 0u\n'}
edited={**options,'local/observe.h':b'#define OBSERVE_DELTA 1u\n'}
pressure=br'''typedef unsigned long u64;
void see_home(u64 *,u64);
u64 advance(u64 start) { u64 x=start; x++; return x; }
u64 guarded(u64 start,int yes) { u64 x=start; if(yes) x++; return x; }
u64 observed(u64 start) {
  u64 x=start;
  see_home(&x,start);
  x++;
  see_home(&x,start+1UL);
  return x;
}
u64 scoped(u64 start) {
  unsigned long x=start;
  { u64 x=start+17UL; x++; if(x!=start+18UL) return x^1UL; }
  { u64 y=start+31UL; y++; if(y!=start+32UL) return x^1UL; }
  x++;
  return x;
}
'''
for extent in (128,136):
    # One qword formal, then N qword automatic neighbors, then x.
    n=extent//8-2
    pressure+=f'u64 frame{extent}(u64 start) {{\n'.encode()
    pressure+=b''.join(f'  u64 g{i}=start+{i}UL;\n'.encode() for i in range(1,n+1))
    pressure+=(f'  u64 x=start; u64 after=start+71UL;\n  x++;\n'
               f'  if(g{n}!=start+{n}UL || after!=start+71UL) return x^1UL;\n'
               '  return x;\n}\n').encode()
control=br'''#include "local/word.h"
unsigned old_dword(unsigned start) {
  unsigned x=start;
  x++;
  return x++;
}
int old_char_pair(const char *p,const char *q) {
  p++,q++;
  return *p-*q;
}
void old_cursor(const unsigned char *p,unsigned n) {
  for(unsigned i=0u;i<n;i++,p+=1) {
    if(p[i]) break;
  }
}
'''
rows,raw_rows,objects,counts=[],[],{},{}
compile_unit=['-MMD','-c','unit.c']
word_error='64-bit integer operation outside scalar transport'
const_error='const-qualified automatic/parameter types outside subset'
hold_dep=b'unit.o: prior.c stored.h\n'
def marked(src,token,step=0):
    i=src.index(token)+step
    return src[:i]+b'@'+src[i:]
def location(s,i):
    return s.count(b'\n',0,i)+1,i-s.rfind(b'\n',0,i)
def at(line,col,why=word_error,file='unit.c'):
    return f'{file}:{line}:{col}: error: {why}\n'.encode()
def old_postfix(src):
    r=src.index(b'++;')+2
    return at(*location(src,r))
def prepare(name,files):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,settings=strict).stdout
    assert run([old,'-E','-P','unit.c'],d,settings=strict).stdout==pp
    write(d,{'unit.i':pp})
    return d,pp
def want_error(compiler,d,data):
    r=run([compiler,*compile_unit],d,status=1,settings=strict)
    assert r.stderr==data and not r.stdout,(d,r.stderr,data)
def held(d):
    assert read(d,'unit.o')==objects['control'] and read(d,'unit.d')==hold_dep
    assert not list(d.glob('.cozaic-*.tmp'))
def seed(d):
    write(d,{'unit.o':objects['control'],'unit.d':hold_dep})
def admit(name,files,*,prior=None,unchanged=False,origin=None):
    d,pp=prepare(name,files)
    gp=run([*ref,'-E','-P','unit.c'],d).stdout
    pt=tokens(pp,d)
    assert pt==tokens(gp,d)
    write(d,{'gcc.i':gp})
    if prior:
        want_error(old,d,prior)
        assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
        seed(d);want_error(old,d,prior);held(d)
        write(d,{'old.err':prior})
    run([cli,*compile_unit],d,settings=strict)
    obj,dep=read(d,'unit.o'),read(d,'unit.d')
    assert dep==('unit.o: '+' '.join(files)+'\n').encode(),(name,dep)
    if unchanged:
        run([old,'-MMD','-MT','unit.o','-c','unit.c','-o','old.o'],d,settings=strict)
        assert (read(d,'old.o'),read(d,'old.d'))==(obj,dep)
    else:
        for opt in (0,2):
            run([*ref,f'-O{opt}','-fPIE','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c','-o',f'gcc{opt}.o'],d)
            assert read(d,'gcc.d')==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if origin:
        assert pp.count(origin)==files['unit.c'].count(origin)==1
        line,col=location(files['unit.c'],files['unit.c'].index(origin))
        row.update(locate=[pp.index(origin)],locations=[dict(file='unit.c',line=line,column=col)])
    rows.append(row);objects[name]=obj;counts[name]=len(pt)

def reject(name,body,why=None,*,prior=None,mapped=False,raw=True,gcc_status=None):
    # A single explicit marker anchors all intentional-change cases.
    # For unchanged cases without a marker, parse and compare the
    # exact incumbent physical origin instead of choosing a new one.
    assert body.count(b'@')<=1
    body0=body.replace(b'@',b'')
    file='bad.h' if mapped else 'unit.c'
    files=({'unit.c':b'#include "bad.h"\r\n','bad.h':b'\r\n'+body0.replace(b'\n',b'\r\n')}
           if mapped else {'unit.c':body0})
    d,pp=prepare(name,files)
    if why:
        offset=body.index(b'@')
        line,col=location(body,offset)
        line+=int(mapped)
        exact=at(line,col,why,file)
    else:
        assert b'@' not in body and not prior
        r=run([old,*compile_unit],d,status=1,settings=strict)
        assert not r.stdout and r.stderr
        exact=r.stderr
        m=re.fullmatch(rb'([^:\n]+):(\d+):(\d+): error: ([^\n]+)\n',exact)
        assert m and m[1].decode()==file
        line,col,why=int(m[2]),int(m[3]),m[4].decode()
        if not mapped:
            lines=body0.splitlines(keepends=True)
            offset=sum(map(len,lines[:line-1]))+col-1
    previous=prior or exact
    want_error(old,d,previous);want_error(cli,d,exact)
    assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
    seed(d);want_error(old,d,previous);held(d);want_error(cli,d,exact);held(d)
    write(d,{'old.err':previous,'diagnostic.txt':exact})
    if gcc_status is not None:run([*ref,'-fsyntax-only','unit.c'],d,status=gcc_status)
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file=file,line=line,column=col,reason=why)))
    if raw:
        assert not mapped and body0.endswith(b'\n') and pp==body0,(name,pp,body0)
        assert offset<len(pp),(name,offset,len(pp))
        raw_rows.append(dict(name=name,source=pp.decode(),why=why,offset=offset))

admit('control',{'unit.c':control,'local/word.h':word},unchanged=True)
anchor=b"e < n && p[e] != '\\n'"
admit('word-route',{'unit.c':unit,**options},prior=old_postfix(unit),origin=anchor)
admit('edited',{'unit.c':unit,**edited},prior=old_postfix(unit))
admit('pressure',{'unit.c':pressure},prior=old_postfix(pressure))

cast=b'(const char *)p'
assert original.count(cast)==1 and location(original,original.index(cast)+1)==(20,52)
same_source=frontier.marked(original)
reject('words-of',same_source,frontier.reason,prior=at(17,38),gcc_status=0)
reject('words-crlf',same_source,frontier.reason,prior=at(18,38,file='bad.h'),mapped=True,raw=False,gcc_status=0)
project=original.replace(b'p = page(name, "en", &n)',b'n = n + 0'.ljust(len(b'p = page(name, "en", &n)')),1)
fallback=original.replace(b'  if (!p) p = page',b'  if (!0) p = page',1)
assert digest(project)=='29b39c821b5b22c49f496dac5b921a483c6e78dfd026d26be26d7c982acad08e'
assert digest(fallback)=='1a65ccc0ea0d42bdab0a2c151d2e7d2ab14d2505ec753647f1e70ce29530df98'
for name,s in (('previous-diagnostic-derivative',project),('prior-if-derivative',fallback)):
    reject(name,frontier.marked(s),frontier.reason,prior=at(17,38),gcc_status=0)

h=b'unsigned long f(unsigned long start){ unsigned long x=start; '
end=b' return x; }\n'
for name,body in (
 ('prefix',b'++x@;'),('decrement',b'x--@;'),('grouped',b'(x)++@;'),
 ('grouped-result',b'(x++@);'),('return-old',b'return x++@;'),
 ('whole-value-add',b'x++ @+ 1UL;'),('init-value',b'unsigned long y=x++@;'),
 ('assign-value',b'x=x++@;'),('condition-value',b'if(x++@) return 1UL;'),
 ('short-circuit',b'if(1 && x++@) return 1UL;'),
 ('while-value',b'while(x++@) break;'),
 ('for-init',b'for(x++@;0;) break;'),
 ('for-update',b'for(;0;x++@) break;'),
 ('for-tail',b'for(;0;start=start,x++@) break;'),
 ('for-test',b'for(;x++@;) break;'),
 ('comma-first',b'x++@, start++;'),
 ('value-comma',b'if((x++@,1)) return 1UL;'),
 ('missing-semi',b'x++'),
 ('before-other-post',b'x++ @+ (start++);'),
 ('no-recursive-unary',b'+x++@;'),
):
    # Assign to a different home: the consumed postfix itself is legal
    # reference C, without an unsequenced modification of the same object.
    if name=='assign-value':body=b'start=x++@;'
    if name=='missing-semi':
        reject(name,h+b'x++ @}\n',word_error,gcc_status=1)
    else:
        reject(name,h+body+end,word_error,gcc_status=0)
reject('formal',b'unsigned long f(unsigned long x){x++@;return x;}\n',word_error,gcc_status=0)
reject('argument',b'void g(unsigned long); '+h+b'g(x++@);'+end,word_error,gcc_status=0)
reject('char-list-tail',b'int f(const char *p,unsigned long start){ unsigned long x=start; p++,x++@;return *p;}\n',
       word_error,gcc_status=0)
reject('wrong-readonly',b'unsigned long f(unsigned long start){ const unsigned long x=start; x@++;return x;}\n',
       'increment needs a writable scalar lvalue',gcc_status=1)
for name,ty in (('signed','long'),('llong','long long'),('ullong','unsigned long long')):
    s=f'{ty} f({ty} v){{ {ty} x=v; x++@;return x;}}\n'.encode()
    reject(name,s,word_error,gcc_status=0)
reject('lex-first',h+b'x++; @float y=0;'+end,
       'C keyword outside the implemented grammar',gcc_status=0)
reject('mapped-value',h+b'return x++@; }\n',word_error,mapped=True,raw=False,gcc_status=0)
for name,body in (
 ('unknown',h+b'other++;'+end),
 ('pointer',b'unsigned char *f(unsigned char *v){unsigned char *x=v;x++;return x;}\n'),
 ('array-base',b'unsigned long f(unsigned long v){unsigned long x[2];x[v]++;return v;}\n'),
 ('static-global',b'static unsigned long x;unsigned long f(void){x++;return x;}\n'),
 ('global',b'unsigned long x;unsigned long f(void){x++;return x;}\n'),
 ('malformed-eof',h+b'x++\n'),
 ('too-many-locals',h+b' '.join(f'unsigned long x{i}=start;'.encode() for i in range(96))+b'x++;'+end),
):
    reject(name,body,raw=name!='malformed-eof')

def decode(name):
    d=out/name
    raw,secs,syms,rel=read_et_rel(d/'unit.o')
    text=next(x for x in secs if x['name']=='.text')
    blob=section_bytes(raw,text)
    asm=run([oracle/'usr/bin/objdump','-d','--insn-width=16','unit.o'],d).stdout
    write(d,{'assembly.txt':asm})
    steps=[]
    for line in asm.splitlines():
        ins=re.fullmatch(rb'\s*([0-9a-f]+):\s*((?:[0-9a-f]{2} )+)\s*([^\s].*)',line)
        if not ins:
            continue
        loc,code,op=int(ins[1],16),bytes.fromhex(ins[2].decode()),ins[3].decode()
        if loc+len(code)<=len(blob) and blob[loc:loc+len(code)]==code:
            steps.append((loc,code,op))
    return steps,{s['name']:s for s in syms if s['type']==2 and s['section']==text['index']},rel,syms
def insn_slice(decoded,n):
    steps,names,*_=decoded
    f=names[n]
    return [x for x in steps if f['value']<=x[0]<f['value']+f['size']]
def expect_incs(decoded,n,homes):
    ops=insn_slice(decoded,n)
    indexes=[i for i,t in enumerate(ops) if t[2].split()[0]=='incq']
    assert len(indexes)==len(homes),(n,ops)
    answer=[]
    for i,disp in zip(indexes,homes):
        enc=b'\x48\xff'+(b'\x45'+bytes([disp&255]) if -128<=disp else b'\x85'+disp.to_bytes(4,'little',signed=True))
        off,b,op=ops[i]
        assert b==enc,(n,b,enc)
        answer.append(dict(at=off,encoding=b.hex(),home=disp))
    return answer,ops,indexes

a=decode('word-route')
inc,body,(ii,)=expect_incs(a,'scan_page',(-64,))
assert body[ii-2][1]==b'\x85\xc0' and body[ii-1][1][:2]==b'\x0f\x84',body[ii-2:ii]
jump=body[ii+1]
assert jump[1][0]==0xe9 and jump[0]+5+int.from_bytes(jump[1][1:],'little',signed=True)<body[ii-2][0]
assert any(op[1]==b'\x0f\xb6\x04\x02' for op in body[:ii-2])
static_calls=[(off,info,add) for off,info,add in a[2] if a[3][info>>32]['name']=='page']
assert len(static_calls)==2 and all(info&0xffffffff==4 and add==-4 for off,info,add in static_calls)
assert not any(inc[0]['at']<=off<inc[0]['at']+4 for off,_,_ in a[2])
machine=dict(scan=dict(inc=inc[0],test=body[ii-2][0],jcc=body[ii-1][0],back=jump[0]))
b=decode('pressure')
for fn,homes in (('advance',(-16,)),('guarded',(-24,)),('observed',(-16,)),
                 ('scoped',(-24,-32,-16)),('frame128',(-128,)),('frame136',(-136,))):
    inc,body,indexes=expect_incs(b,fn,homes)
    machine[fn]=inc
    if fn=='advance':
        i,=indexes
        assert body[i+1][1]==b'\x48\x8b\x85\xf0\xff\xff\xff' and body[i+2][1]==b'\xc9'
    if fn=='guarded':
        i,=indexes
        assert body[i-2][1]==b'\x85\xc0' and body[i-1][1][:2]==b'\x0f\x84'
    if fn=='observed':
        actual=[(off,info,add) for off,info,add in b[2] if b[3][info>>32]['name']=='see_home']
        assert len(actual)==2 and all(info&0xffffffff==4 and add==-4 for off,info,add in actual)
        assert actual[0][0]<inc[0]['at']<actual[1][0]
assert len(b[2])==2
c=decode('control')
old_homes,_,_=expect_incs(c,'old_char_pair',(-8,-16))
assert any(x[1]==bytes.fromhex('488345f801') for x in insn_slice(c,'old_cursor'))
assert not any(x[2].split()[0]=='incq' for x in insn_slice(c,'old_dword'))
machine['oldChar']=old_homes

driver=here/'qword_postfix_driver.c'
want=b'routes=27690 ja=13845 en=23075 scalar_vectors=75 observed_homes=150\n'
write(out,{'expected.stdout':want,'reference-root.txt':str(oracle).encode()+b'\n'})
for opt in (0,2):
    run([*ref,f'-O{opt}','-fPIE','-c',driver,'-o',f'driver{opt}.o'])
styles={'pie':['-pie'],'no-pie':['-static','-no-pie']}
links=[]
def e_type(d,name):
    hdr=read(d,name)[:20]
    assert hdr[:6]==bytes.fromhex('7f454c460201') and hdr[18:20]==b'\x3e\x00'
    return int.from_bytes(hdr[16:18],'little')
def link(tag,left,right,opt,style,*,variant='word-route',args=(),status=0,web=False):
    exe='reference-'+tag
    run([*ref,*styles[style],'-Wl,-z,text',out/f'driver{opt}.o',
         out/variant/left,out/'pressure'/right,'-o',exe])
    assert e_type(out,exe)==(3 if style=='pie' else 2)
    r=run([out/exe,*args],status=status)
    assert r.stdout==(b'' if status else want) and not r.stderr
    write(out,{exe+'.stdout':r.stdout})
    if web:
        links.append(dict(names=[variant,'pressure'],parts=[left,right],driver=opt,
                          pie=style,status=status,args=list(args)))
versions=('unit.o','gcc0.o','gcc2.o')
for left,right,opt,style in product(versions,versions,(0,2),styles):
    link(f'{left}-{right}-o{opt}-{style}',left,right,opt,style,
         web=opt==2 and 'unit.o' in (left,right))
link('edited','unit.o','unit.o',2,'pie',variant='edited',args=('edited',),web=True)
link('old-edit-assumption','unit.o','unit.o',2,'no-pie',variant='edited',status=21,web=True)

tr=out/'source-ubsan'
needle=b'u64 advance(u64 start) { u64 x=start; x++; return x; }'
assert pressure.count(needle)==1
wrong=pressure.replace(needle,needle.replace(b'x++;',b'x=(u64)(unsigned)(x+1UL);'))
double=pressure.replace(needle,needle.replace(b'x++;',b'x++; x++;'))
write(tr,{'unit.c':unit,'pressure.c':pressure,'narrow.c':wrong,'double.c':double,**options})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'unit.c','pressure.c',driver,'-o','checked'],tr)
assert run([tr/'checked'],tr).stdout==want
for name in ('narrow','double'):
    run([*ref,'-O2','unit.c',name+'.c',driver,'-o',name],tr)
    r=run([tr/name],tr,status=61)
    assert not r.stdout and not r.stderr

bdir=out/'make'
rule=b'''app: unit.o pressure.o control.o driver.o
	$(LINKER) $(REF_FLAGS) -Wl,-z,text -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d pressure.d control.d
'''
write(bdir,{'unit.c':unit,'pressure.c':pressure,'control.c':control,**options,
            'driver.o':read(out,'driver2.o'),'Makefile':rule})
for f in ('unit.c','pressure.c','control.c','driver.o','local/word.h','local/observe.h'):
    os.utime(bdir/f,(1700000000,1700000000))
make_run=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*make_run,'app'],bdir);run([*make_run,'-q','app'],bdir)
assert run([bdir/'app'],bdir).stdout==want
paths=('app','unit.o','pressure.o','control.o','driver.o')
for epoch,change in ((1700000001,True),(1700000003,False)):
    for f in paths:os.utime(bdir/f,(epoch,epoch))
    run([*make_run,'-q','app'],bdir)
    write(bdir,{'local/observe.h':(edited if change else options)['local/observe.h']})
    os.utime(bdir/'local/observe.h',(epoch+1,epoch+1))
    run([*make_run,'-q','app'],bdir,status=1)
    run([*make_run,'app'],bdir);run([*make_run,'-q','app'],bdir)
    assert run([bdir/'app',*(['edited'] if change else [])],bdir).stdout==want
    assert {f for f in paths if (bdir/f).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
    assert read(bdir,'unit.o')==objects['edited' if change else 'word-route']
    assert read(bdir,'unit.d')==b'unit.o: unit.c local/word.h local/observe.h\n'
    assert read(bdir,'pressure.o')==objects['pressure'] and read(bdir,'control.o')==objects['control']
    assert read(bdir,'local/word.h')==word
record=dict(fixtures=len(rows),rejects=sum('error' in x for x in rows),tokens=counts['word-route'],
    untouchedWordHeader=digest(word),wordsOfFirst=frontier.position,mixedNativeLinks=36,nativeElfTypes={'dyn':18,'exec':18},
    wrongNarrowExit=61,wrongDoubleExit=61,workerLinks=len(links),selectiveMake=True,sourceUbTrap=True,
    objects={k:digest(v) for k,v in objects.items()},runtime=want.decode().strip(),decoded=machine)
for name,x in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{name+'.json':(json.dumps(x,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
