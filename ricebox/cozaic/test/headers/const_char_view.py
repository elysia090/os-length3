#!/usr/bin/env python3
"""Closed const-char views of existing automatic mutable byte bases."""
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

# Source fixtures appear before their shared paired gate.
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert digest(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
o=(here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
words=(b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
       b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+
       b''.join(o[34:38])+b'\n'+b''.join(o[191:209])+
       b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert digest(words)=='46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
assert o[180].strip()==b'u8 *path = grab(4096);'
assert o[184].strip()==b'u8 *p = slurp((const char *)path, 4096, len);'
# Real original statements/signatures. Providers are typed in-memory
# adapters, not the rest of Otter's parser, allocation or file work.
unit=(b'#include "word.h"\nu8 *grab(u64);\nu8 *slurp(const char *,u64,u64 *);\n'
      b'u8 *read_page_fragment(u64 *len) {\n'+o[180]+o[184]+b'  return p;\n}\n')
starts=b''.join(o[34:38])
prefix=(b'#include "word.h"\n'+starts+b'''
int has_http_prefix(u8 *dst,const u8 *src,u32 n) {
  u8 *p=dst;
  if(n<5u) return 0;
  lower(p,src,n);
  return starts((const char *)p,"<http");
}
''')
assert digest(unit)=='332eddad5413b90a1597d144448f3f451d5cbeba210c3a85b903fb56eb34a2da'
assert digest(prefix)=='6c6e8f93946f67796685760f2a26b284501af88fa7f6d5ac64cec701d2975916'
pcheck=unit.replace(b'const char *',b'unsigned char *').replace(b'(unsigned char *)path',b'path')
assert digest(pcheck)=='2f1316ddf6fc9eb3917237b2e9c5ad8877022c236a584ddcf4eb30d472e2d6d5'
# Independent selective Make control: one authored prefix boundary,
# with the complete original starts body and both real page lines held.
prefixed=prefix.replace(b'#include "word.h"\n',b'#include "word.h"\n#include "observe.h"\n',1).replace(b'if(n<5u)',b'if(n<MIN_BYTES)',1)
base_header=b'#define MIN_BYTES 5u\n'
edit_header=b'#define MIN_BYTES 6u\n'
pressure=br'''typedef unsigned char u8;
typedef unsigned long u64;
u64 char_seen(const char *,u64);
u64 char_seventh(u64,u64,u64,u64,u64,u64,const char *);
#define VIEW(v) (const char *)v
u64 view_first(u8 *a,u8 *b,int change) {
  u8 *p=a;
  u64 x=char_seen((const char *)p,11UL);
  if(change) p=b;
  { u8 *p=b; x=x+char_seen((const char *)p,22UL); }
  return x+char_seen(VIEW(p),33UL);
}
u64 view_stack(u8 *a) {
  u8 *p=a;
  return char_seventh(0x100000000UL,3UL,5UL,7UL,9UL,11UL,( const char* ) p);
}
'''
rows,raw_rows,objects,counts=[],[],{},{}
compile_unit=['-MMD','-c','unit.c']
const_error='const-qualified automatic/parameter types outside subset'
hold_dep=b'unit.o: prior.c stored.h\n'
def marked(src,token,step=0):
    i=src.index(token)+step
    return src[:i]+b'@'+src[i:]
def location(s,i):
    return s.count(b'\n',0,i)+1,i-s.rfind(b'\n',0,i)
def at(line,col,why=const_error,file='unit.c'):
    return f'{file}:{line}:{col}: error: {why}\n'.encode()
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


def before(s):
    i=s.index(b'(const char *)p')+1
    return at(*location(s,i))

admit('control',{'unit.c':pcheck,'word.h':word},unchanged=True)
admit('word-route',{'unit.c':unit,'word.h':word},prior=at(6,20),origin=b'(const char *)path')
assert objects['word-route']==objects['control'] and len(objects['control'])==4104
admit('prefix',{'unit.c':prefix,'word.h':word},prior=at(11,18),origin=b'(const char *)p')
admit('edit-base',{'unit.c':prefixed,'word.h':word,'observe.h':base_header},prior=before(prefixed))
admit('edited',{'unit.c':prefixed,'word.h':word,'observe.h':edit_header},prior=before(prefixed))
assert objects['prefix']==objects['edit-base']!=objects['edited']
admit('pressure',{'unit.c':pressure},prior=at(8,20),origin=b'( const char* ) p')
assert counts['word-route']==935 and counts['prefix']==966

cast=b'(const char *)p'
assert words.count(cast)==1 and location(words,words.index(cast)+1)==(20,52)
original=frontier.marked(words)
reject('words-of',original,frontier.reason,prior=at(20,52),gcc_status=0)
reject('words-crlf',original,frontier.reason,prior=at(21,52,file='bad.h'),mapped=True,raw=False,gcc_status=0)
hdr=b'typedef unsigned char u8; int seen(const char *); '
h=hdr+b'int f(u8 *seed){u8 *p=seed; '
end=b' return 0;}\n'
for name,body,gcc_status in (
 ('open-offset',b'return seen((@const char *)p+1);',0),
 ('block-expression',b'return seen((@const char *)(p));',0),
 ('grouped-view',b'return seen(((@const char *)p));',0),
 ('computed-operand',b'return seen((@const char *)(p+1));',0),
 ('member-tail',b'return seen((@const char *)p.field);',1),
 ('index-tail',b'return seen((@const char *)p[0]);',None),
 ('postfix-tail',b'return seen((@const char *)p++);',0),
 ('conditional-value',b'return seen(1?(@const char *)p:"");',0),
 ('value-arithmetic',b'return ((@const char *)p)[0];',0),
 ('untyped-cast',b'(@const char *)p;',0),
 ('initializer',b'int x=((@const char *)p)[0];',0),
 ('assignment',b'int x=0; x=((@const char *)p)[0];',0),
 ('unknown-base',b'return seen((@const char *)q);',1),
 ('numeric-base',b'return seen((@const char *)0);',0),
 ('call-base',b'return seen((@const char *)seed());',1),
 ('miss-star',b'return seen((@const char)p);',None),
 ('missing-close',b'return seen((@const char *p);',1),
 ('extra-word',b'return seen((@const char *)p z);',1),
):
    reject(name,h+body+end,const_error,gcc_status=gcc_status)
reject('unary-parent',h+b'return seen(@*((const char *)p));'+end,
       'unsupported or missing expression',gcc_status=1)
for name,src in (
 ('receiver-uchar',b'int seen(const unsigned char *);int f(unsigned char *q){unsigned char *p=q;return seen((const char *)p);}\n'),
 ('receiver-integer',b'int seen(unsigned long);int f(unsigned char *q){unsigned char *p=q;return seen((const char *)p);}\n'),
 ('later-public',b'int f(unsigned char *q){unsigned char *p=q;return seen((const char *)p);}int seen(const char *);\n'),
 ('later-local',b'int f(unsigned char *q){unsigned char *p=q;return seen((const char *)p);}static int seen(const char *s){return *s;}\n'),
 ('absent-target',b'int f(unsigned char *q){unsigned char *p=q;return seen((const char *)p);}\n'),
 ('source-formal',hdr+b'int f(u8 *p){return seen((const char *)p);}\n'),
 ('const-source',hdr+b'int f(const u8 *q){const u8 *p=q;return seen((const char *)p);}\n'),
 ('char-source',hdr+b'int f(const char *q){return seen((const char *)q);}\n'),
 ('wrong-shadow',hdr+b'int f(u8 *seed){u8 *p=seed;{unsigned long p=4UL;return seen((const char *)p);}}\n'),
 ('pending',b'unsigned char *get(const char *);unsigned char *f(void){unsigned char *p=get((const char *)p);return p;}\n'),
 ('pending-shadow',b'unsigned char *get(const char *);unsigned char *f(unsigned char *q){unsigned char *p=q;{unsigned char *p=get((const char *)p);return p;}}\n'),
 ('integer-typedef',hdr+b'typedef unsigned long n;int f(u8 *q){u8 *p=q;n x=0;return seen((const char *)x);}\n'),
 ('qualifier-order',h+b'return seen((char const *)p);'+end),
 ('uchar-target',h+b'return seen((const unsigned char *)p);'+end),
 ('char-unqualified',h+b'return seen((char *)p);'+end),
 ('signed-target',h+b'return seen((const signed char *)p);'+end),
 ('pointer-qualifier',h+b'return seen((const char *const)p);'+end),
 ('typedef-target',hdr+b'typedef char cc;int f(u8 *q){u8 *p=q;return seen((const cc *)p);}\n'),
 ('lex-priority',h+b'seen((const char *)p); float z=0;'+end),
 ('source-object',hdr+b'u8 *p;int f(void){return seen((const char *)p);}\n'),
 ('malformed-eof',h+b'return seen((const char *)\n'),
):
    reject(name,src,raw=name!='malformed-eof')
# The complete typed first argument now advances to ordinary call-shape
# diagnostics, even though the caller still rejects and publishes nothing.
arity=h+b'return @seen((const char *)p,0);'+end
reject('arity',arity,'wrong number of call arguments',prior=before(arity.replace(b'@',b'')),gcc_status=1)
site=h+b'return seen((@const char *)p+1);'+end
reject('mapped-offset',site,const_error,mapped=True,raw=False,gcc_status=0)

# Decode real instruction boundaries and exact relocation families.
def decode(name):
    d=out/name
    raw,secs,symbols,rels=read_et_rel(d/'unit.o')
    text=next(s for s in secs if s['name']=='.text')
    blob=section_bytes(raw,text)
    asm=run([oracle/'usr/bin/objdump','-d','--insn-width=16','unit.o'],d).stdout
    write(d,{'assembly.txt':asm})
    code=[]
    for row in asm.splitlines():
        m=re.fullmatch(rb'\s*([0-9a-f]+):\s*((?:[0-9a-f]{2} )+)\s*([^\s].*)',row)
        if not m:continue
        off,b=int(m[1],16),bytes.fromhex(m[2].decode())
        if blob[off:off+len(b)]==b:code.append((off,b))
    fns={s['name']:s for s in symbols if s['type']==2 and s['section']==text['index']}
    return code,fns,symbols,rels,blob
def extent(decoded,name):
    x=decoded[1][name]
    return x['value'],x['value']+x['size']
def instructions(decoded,name):
    lo,hi=extent(decoded,name)
    return [(a,b) for a,b in decoded[0] if lo<=a<hi]
def external_sites(decoded,name,target):
    lo,hi=extent(decoded,name)
    out=[]
    for off,info,add in decoded[3]:
        if lo<off<hi and decoded[2][info>>32]['name']==target:
            assert info&0xffffffff==4 and add==-4
            assert decoded[4][off-1:off+4]==b'\xe8'+b'\0'*4
            out.append(off-1)
    return out
def home(disp):
    return b'\x48\x8b\x85'+disp.to_bytes(4,'little',signed=True)
def read_and_place(code,disp,store=b'\x48\x89\x04\x24'):
    out=[]
    for (a,b),(z,w) in zip(code,code[1:]):
        if b==home(disp) and w==store:
            assert a+len(b)==z
            out.append(a)
    return out
a=decode('word-route'); name='read_page_fragment'
grab,=external_sites(a,name,'grab'); slurp,=external_sites(a,name,'slurp')
load,=read_and_place(instructions(a,name),-16)
assert grab<load<slurp and len(a[3])==2
b=decode('prefix'); name='has_http_prefix'
st=b[1]['starts'];assert st['bind']==0
code=instructions(b,name)
start_call,=[off for off,bb in code if bb[0]==0xe8 and off+5+int.from_bytes(bb[1:],'little',signed=True)==st['value']]
assert any(bb==home(-32) for off,bb in code if off<start_call)
assert len(b[3])==1 and b[3][0][1]&0xffffffff==2 and b[3][0][2]==-4
p=decode('pressure'); ins=instructions(p,'view_first')
f1,f2,f3=external_sites(p,'view_first','char_seen')
homes=read_and_place(ins,-32); inner,=read_and_place(ins,-48)
assert len(homes)==2 and homes[0]<f1<inner<f2<homes[1]<f3
S7,=external_sites(p,'view_stack','char_seventh')
arg7,=read_and_place(instructions(p,'view_stack'),-16,b'\x48\x89\x44\x24\x30')
assert arg7<S7 and len(p[3])==4
machine=dict(page=dict(grab=grab,homeLoad=load,slurp=slurp,nominalComparator=True),
             prefix=dict(localStarts=start_call,literalPC32=b[3][0][0]),
             pressure=dict(first=homes[0],shadow=inner,rebound=homes[1],lastStack=arg7,call=S7))

driver=here/'const_char_view_driver.c';high_driver=here/'const_char_view_high_driver.c'
want=b'page_routes=64 calls=128 prefixes=520 identities=384 stack=128\n'
want_high=b'mapped_high=0000000100000000 identities=4\n'
write(out,{'expected.stdout':want,'expected-high.stdout':want_high,'reference-root.txt':str(oracle).encode()+b'\n'})
for opt in (0,2):
    run([*ref,f'-O{opt}','-fPIE','-c',driver,'-o',f'driver{opt}.o'])
    run([*ref,f'-O{opt}','-mcmodel=large','-fPIC','-c',high_driver,'-o',f'high{opt}.o'])
styles={'pie':['-pie'],'no-pie':['-static','-no-pie']}
links=[]
def e_type(name):
    hdr=read(out,name)[:20]
    assert hdr[:6]==bytes.fromhex('7f454c460201') and hdr[18:20]==b'\x3e\x00'
    return int.from_bytes(hdr[16:18],'little')
def link(label,names,parts,opt,style,*,args=(),status=0,web=False,high=False):
    exe='reference-'+label
    flags=[*styles[style],'-Wl,-z,text']
    if high:flags.append('-Wl,--section-start=.proof_high=0x100000000')
    run([*ref,*flags,out/(('high' if high else 'driver')+str(opt)+'.o'),
         *(out/n/f for n,f in zip(names,parts)),'-o',exe])
    assert e_type(exe)==(3 if style=='pie' else 2)
    if high:
        assert style=='no-pie' and (out/exe).stat().st_size<128*1024
        elf=run([oracle/'usr/bin/readelf','-W','-h','-l','-S','-d',exe]).stdout
        assert re.search(rb'\.proof_high\s+PROGBITS\s+0*100000000\s+[0-9a-f]+\s+0*30\s+',elf),elf
        assert re.search(rb'LOAD\s+0x[0-9a-f]+\s+0x0*100000000\s+0x0*100000000\s+0x0*30\s+0x0*30\s+RW\s+',elf),elf
        assert b'TEXTREL' not in elf and re.search(rb'GNU_STACK .* RW\s+',elf),elf
        write(out,{exe+'.elf':elf})
    r=run([out/exe,*args],status=status)
    assert r.stdout==(b'' if status else want_high if high else want) and not r.stderr,(label,r)
    write(out,{exe+'.stdout':r.stdout})
    if web:
        links.append(dict(names=names,parts=parts,driver=opt,pie=style,status=status,args=list(args),high=high))
choices=('unit.o','gcc0.o','gcc2.o')
for i,j,opt,style in product(range(3),range(3),(0,2),styles):
    parts=[choices[i],choices[j],choices[(i+j)%3]]
    link(f'{i}-{j}-o{opt}-{style}',['word-route','prefix','pressure'],parts,opt,style,
         web=opt==2 and 'unit.o' in parts)
link('edited',['word-route','edited','pressure'],['unit.o']*3,2,'pie',args=('edited',),web=True)
link('edited-old-assumption',['word-route','edited','pressure'],['unit.o']*3,2,'no-pie',status=34,web=True)
for obj,opt in product(choices,(0,2)):
    link(f'mapped-{obj}-o{opt}',['pressure'],[obj],opt,'no-pie',web=obj=='unit.o',high=True)

checked=out/'source-ubsan'
old_field=b'char_seen((const char *)p,11UL)'
wrong=pressure.replace(old_field,b'char_seen((const char *)b,11UL)',1)
assert pressure.count(old_field)==1 and wrong!=pressure
write(checked,{'page.c':unit,'prefix.c':prefix,'pressure.c':pressure,'wrong.c':wrong,'word.h':word})
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     'page.c','prefix.c','pressure.c',driver,'-o','checked'],checked)
assert run([checked/'checked'],checked).stdout==want
run([*ref,'-O2','page.c','prefix.c','wrong.c',driver,'-o','wrong'],checked)
r=run([checked/'wrong'],checked,status=45)
assert not r.stdout and not r.stderr

md=out/'make'
rule=b'''app: unit.o prefix.o pressure.o driver.o
	$(LINKER) $(REF_FLAGS) -Wl,-z,text -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d prefix.d pressure.d
'''
write(md,{'unit.c':unit,'prefix.c':prefixed,'pressure.c':pressure,'word.h':word,
          'observe.h':base_header,'driver.o':read(out,'driver2.o'),'Makefile':rule})
for f in ('unit.c','prefix.c','pressure.c','word.h','observe.h','driver.o'):
    os.utime(md/f,(1700000000,1700000000))
gate=[make,'-rR',f'COZAIC={cli}',f'LINKER={gcc}','REF_FLAGS='+' '.join(map(str,ref[1:]))]
run([*gate,'app'],md);run([*gate,'-q','app'],md)
assert run([md/'app'],md).stdout==want
made=('app','unit.o','prefix.o','pressure.o','driver.o')
for epoch,change in ((1700000001,True),(1700000003,False)):
    for f in made:os.utime(md/f,(epoch,epoch))
    run([*gate,'-q','app'],md)
    write(md,{'observe.h':edit_header if change else base_header})
    os.utime(md/'observe.h',(epoch+1,epoch+1))
    run([*gate,'-q','app'],md,status=1);run([*gate,'app'],md);run([*gate,'-q','app'],md)
    assert run([md/'app',*(['edited'] if change else [])],md).stdout==want
    assert {f for f in made if (md/f).stat().st_mtime_ns!=epoch*10**9}=={'app','prefix.o'}
    assert read(md,'prefix.o')==objects['edited' if change else 'edit-base']
    assert read(md,'prefix.d')==b'prefix.o: prefix.c word.h observe.h\n'
    assert read(md,'unit.d')==b'unit.o: unit.c word.h\n'
    assert read(md,'unit.o')==objects['word-route'] and read(md,'pressure.o')==objects['pressure']
    assert read(md,'word.h')==word
record=dict(fixtures=len(rows),rejects=sum('error' in r for r in rows),tokens={k:counts[k] for k in ('word-route','prefix')},
    untouchedWordHeader=digest(word),wordsOfFirst=frontier.position,mixedNativeLinks=36,nativeElfTypes={'dyn':18,'exec':18},
    mappedHighLinks=6,wrongIdentityExit=45,workerLinks=len(links),selectiveMake=True,sourceUbTrap=True,
    objects={k:digest(v) for k,v in objects.items()},runtime=want.decode().strip(),
    highRuntime=want_high.decode().strip(),decoded=machine)
for k,v in (('manifest',rows),('native',record),('links',links),('raw',raw_rows)):
    write(out,{k+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(record,indent=2))
