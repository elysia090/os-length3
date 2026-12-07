#!/usr/bin/env python3
"""Ordinary file-scope static definitions reuse the exact local ELF path."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p = argparse.ArgumentParser(description=__doc__)
for opt in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+opt, required=True, type=Path)
a = p.parse_args()
cli, old, root, out = (getattr(a,k).resolve() for k in
                       ('compiler','baseline','reference_root','results'))
out.mkdir(parents=True,exist_ok=True)
env = {**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES',
          'MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(k,None)
strict = {**env,'PATH':''}


def run(argv,cwd=out,*,settings=env,status=0):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,
                     capture_output=True,timeout=30)
    assert r.returncode==status,(argv,r.returncode,r.stdout,r.stderr)
    return r


def sha(data):
    return hashlib.sha256(data).hexdigest()


def write(d,files):
    d.mkdir(exist_ok=True,parents=True)
    for name,data in files.items():
        (d/name).write_bytes(data)


gcc,make=(root/'usr/bin'/r for r in ('gcc','make'))
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors']
ld=env.get('CC_LINKER','cc')
rows,links=[],[]
legacy_scope='only file-scope static inline function definitions are supported'
locals_error='redeclaration of a static inline function is outside subset'
missing='unsupported or missing expression'


def inline_twin(b):
    return re.sub(rb'\bstatic (?!inline )',b'static inline ',b)


def admit(name,source,include=None,*,twin=True,gcc_opts=('-O0',),locate=None):
    d=out/name
    files={'unit.c':source,**(include or {})}
    write(d,files)
    opt=['-E','-P','unit.c']
    pp=run([cli,*opt],d,settings=strict).stdout
    assert pp==run([old,*opt],d,settings=strict).stdout
    (d/'unit.i').write_bytes(pp)
    args=['-MMD','-c','unit.c']
    run([cli,*args],d,settings=strict)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==dep
    for o in gcc_opts:
        run([*ref,o,*args,'-MT','unit.o','-MF','gcc.d','-o',f'gcc{o[-1]}.o'],d)
        assert (d/'gcc.d').read_bytes()==dep
    other=d/'twin'
    write(other,{k:inline_twin(v) if twin else v for k,v in files.items()})
    run([old,*args],other,settings=strict)
    assert (other/'unit.o').read_bytes()==(d/'unit.o').read_bytes()
    assert (other/'unit.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if locate:
        token,file,line,column=locate
        row.update(locate=[pp.index(token)],locations=[dict(file=file,line=line,column=column)])
    rows.append(row)
    return d


def text(d):
    obj=d/'unit.o'
    raw,secs,syms,refs=read_et_rel(obj)
    sec=next(s for s in secs if s['name']=='.text')
    sym=next(s for s in secs if s['name']=='.symtab')
    code=section_bytes(raw,sec)
    funcs={s['name']:s for s in syms if s['type']==2 and s['section']==sec['index']}
    return code,decode_text(obj,code),funcs,sym,syms,refs


def calls(d,expected):
    code,ops,funcs,_,_,refs=text(d)
    relocated={off-1 for off,info,_ in refs if info&0xffffffff==4}
    lookup={f['value']:s for s,f in funcs.items()}
    seen=[]
    for at,(n,_) in ops.items():
        if n!=5 or code[at]!=0xe8 or at in relocated:continue
        who,=[name for name,f in funcs.items() if includes(f,at,n)]
        disp,=struct.unpack_from('<i',code,at+1)
        target=at+5+disp
        assert target in lookup,(d,who,at,disp)
        seen.append(dict(caller=who,callee=lookup[target],at=at,disp=disp,target=target))
    assert [(x['caller'],x['callee']) for x in seen]==expected,(d,seen,expected)
    return seen


ricebox=here.parents[2]
word=(ricebox/'toolchain/word.h').read_bytes()
zoxide=(ricebox/'you/zoxide/zoxide.c').read_bytes()
assert sha(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
assert sha(zoxide)=='759240cb78f6886557e1fcb3716fbc1f1061512fdb5fc7f40c07b9b20e97801a'
u32=word[476:502]
small=zoxide[23503:24499]
assert sha(small)=='7e4e4a426ed65cfa366b0ae2a99bdc0eea3f4cc7a8b398e7aee3ae1131e01c96'
wrapper=b'u32 small_entry(u32 x) { return small(x); }\n'
header=u32+small
original=header+wrapper
assert len(original)==1066 and sha(original)=='2ab44d6cbd47698009770aba8c77ff233363b0d6df2cc080074e9f54277344a9'
assert sha(inline_twin(original))=='c25a8b4d17e5747fc59317a7cf384085fb2e3102b2588cdfba2d429b53998f11'
history=out/'historical-small'
write(history,{'unit.c':original})
err=run([old,'-MMD','-c','unit.c'],history,settings=strict,status=1)
assert not err.stdout and err.stderr==f'unit.c:2:1: error: {legacy_scope}\n'.encode()
assert not list(history.glob('unit.[od]'))
(history/'old.err').write_bytes(err.stderr)
base=admit('small',original,gcc_opts=('-O0','-O2'),
           locate=(b'static u32 small','unit.c',2,1))
stock=(base/'unit.o').read_bytes()
assert len(stock)==2904 and sha(stock)=='9e9fe6baf88fbf39bd12f1cb32ae34549f502468a7dbfa52fcbd5ebcad810504'
_,_,func,tab,sym,rel=text(base)
assert list(func)==['small','small_entry'] and tab['info']==3 and not rel
assert [(s['name'],s['bind']) for s in sym[2:]]==[('small',0),('small_entry',1)]
direct=calls(base,[('small_entry','small')])
assert direct==[dict(caller='small_entry',callee='small',at=0x808,disp=-0x80d,target=0)]

src=b'#include "small.h"\n'+wrapper
assert header.count(b'if (c == 0x178) return 0xFF;')==1
edited=header.replace(b'if (c == 0x178) return 0xFF;',b'if (c == 0x178) return 0xFE;')
quote=admit('header',src,{'small.h':header},locate=(b'static u32 small','small.h',2,1))
edit=admit('edited',src,{'small.h':edited},gcc_opts=('-O0','-O2'))
changed=(edit/'unit.o').read_bytes()
assert len(edited)==len(header) and stock==(quote/'unit.o').read_bytes()!=changed

# Identical true GCC driver for both production routes and two
# independent pinned GCC optimization levels. No libc call by Cozaic.
driver=b'''extern int putchar(int);
unsigned int small_entry(unsigned int);
static void emit(unsigned int x){
  unsigned int y=small_entry(x);
  for(unsigned int s=0;s<32;s+=8)putchar((y>>s)&255u);
}
int main(void){
  _Static_assert(sizeof(unsigned int)==4, "u32 oracle");
  for(unsigned int i=0;i<65536u;i++)emit(i);
  unsigned int x=0x71a9c3ebu;
  for(unsigned int i=0;i<512u;i++){
    x=1664525u*x+1013904223u;
    emit(x|0x00010000u);
  }
  emit(0xffffu);emit(0x10000u);emit(0x10ffffu);emit(0x110000u);emit(0xffffffffu);
  return 0;
}
'''
write(out,{'small-driver.c':driver})
run([*ref,'-O2','-c','small-driver.c'])
for d in (base,edit):
    receipts=[]
    for o in ('unit.o','gcc0.o','gcc2.o'):
        app='app-'+o.removesuffix('.o')
        run([ld,out/'small-driver.o',o,'-o',app],d)
        receipts.append(run(['./'+app],d).stdout)
    assert receipts[0]==receipts[1]==receipts[2] and len(receipts[0])==66053*4
    file=d.name+'.values'
    (out/file).write_bytes(receipts[0])
    links.append(dict(cases=[d.name],driver='small-driver',stdout=file))
values=(out/'small.values').read_bytes()
edit_values=(out/'edited.values').read_bytes()
assert sha(values)=='f8d70dc8449f472ccc4826d7474fcc69a5ef0c69c87b30367a28dbae28955374'
spot=4*0x178
assert values[spot:spot+4]==b'\xff\0\0\0' and edit_values==values[:spot]+b'\xfe\0\0\0'+values[spot+4:]
ordinary=[n for n, in struct.iter_unpack('<I',values)]
assert sum(i!=n for i,n in enumerate(ordinary[:65536]))==337
assert all(ordinary[i]==i for i in range(0xff3b,65536))

with tempfile.TemporaryDirectory(prefix='cozaic-static-definitions-make-') as t:
    d=Path(t)
    write(d,{'unit.c':src,'small.h':header,'driver.c':driver,
             'independent.c':b'int independent(void){return 83;}\n'})
    (d/'Makefile').write_text('''app: unit.o independent.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -MMD -c $<
independent.o: independent.c
	$(COZAIC) -MMD -c $<
driver.o: driver.c
	$(GCC) -c $< -o $@
-include unit.d independent.d
''')
    for q in d.iterdir():os.utime(q,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),'LINKER='+ld,
         'GCC='+' '.join(map(str,[*ref,'-O2']))]
    run(cmd,d);assert run(['./app'],d).stdout==values;run([*cmd,'-q'],d)
    outputs=('app','unit.o','driver.o','independent.o')
    for i,contents,want,obj in ((1,edited,edit_values,changed),(3,header,values,stock)):
        e=1700000000+i
        for f in outputs:os.utime(d/f,(e,e))
        (d/'small.h').write_bytes(contents);os.utime(d/'small.h',(e+1,e+1))
        run([*cmd,'-q'],d,status=1);run(cmd,d)
        assert run(['./app'],d).stdout==want;run([*cmd,'-q'],d)
        assert {f for f in outputs if (d/f).stat().st_mtime_ns!=e*10**9}=={'app','unit.o'}
        assert (d/'unit.o').read_bytes()==obj and (d/'unit.d').read_bytes()==b'unit.o: unit.c small.h\n'

# Reuse one local object kind for qword caller, void helper,
# ordinary external symbols, and recursion at text offset zero.
mixed=admit('mixed',b'''extern int add(int);
extern int tally;
static int down(int n){if(n)return n+down(n-1);return 7;}
long wrap(long);
static void mark(int x){tally=add(x);return;}
long wrap(long x){mark(down(3));return x+tally;}
''')
peer=admit('peer',b'static int down(int n){return n+100;} int other(int n){return down(n);}\n')
a=calls(mixed,[('down','down'),('wrap','down'),('wrap','mark')])
assert a[0]['target']==0 and a[-1]['disp']>0
assert calls(peer,[('other','down')])[0]['target']==0
code,_,_,table,symbols,refs=text(mixed)
assert table['info']==4
assert [(s['name'],s['bind']) for s in symbols[2:4]]==[('down',0),('mark',0)]
assert [(symbols[r>>32]['name'],r&0xffffffff,y) for _,r,y in refs]==[
    ('tally',9,-4),('tally',9,-4),('add',4,-4)]
for off,r,_ in refs:
    if r&0xffffffff==4:assert code[off-1]==0xe8
    else:assert code[off-3:off]==b'\x48\x8b\x15'
only=admit('local-only',b'static int alone(void){return 23;}\n')
assert text(only)[3]['info']==3 and list(text(only)[2])==['alone']
admit('old-public',b'int simple(int x){return x+3;}\n',twin=False)
mixdrv=b'''int tally;
int add(int x){return x+2;}
int down(int x){return x+200;}
long wrap(long);
int other(int);
int main(void){int ch=3;return wrap(0x100000000L)!=0x10000000fL||tally!=15||other(ch)!=103||down(ch)!=203;}
'''
write(out,{'mixed-driver.c':mixdrv})
run([*ref,'-O2','-c','mixed-driver.c'])
order_count=0
for names in (['mixed','peer'],['peer','mixed']):
    for one,two in itertools.product(('unit.o','gcc0.o'),repeat=2):
        run([ld,out/'mixed-driver.o',out/names[0]/one,out/names[1]/two,'-o','mix-check'])
        run(['./mix-check']);order_count+=1
    links.append(dict(cases=names,driver='mixed-driver'))

# The one retired historical negative is rerun with precisely the
# same input and already-held outputs as static-inline.py.
old_input=b'// physical prefix\r\nstatic int f(void){return 1;}\r\n'
assert sha(old_input)=='86091bcde80dbd54faeb377d9902668c9f5c2124a47986483baa29ea83ca3b29'
d=out/'historical-plain-static'
rot=zoxide.splitlines(keepends=True)[175]
u64=word[431:458]
write(d,{'unit.c':u64+b'u64 wrap_a(u64 x,int r);\n#include "rotate.h"\nu64 wrap_a(u64 x,int r){ return rotl(x,r); }\n',
         'rotate.h':rot})
run([old,'-MMD','-c','unit.c'],d,settings=strict)
held=(d/'unit.o').read_bytes()
assert sha(held)=='0428628801df21a8aa5992ea8f5506cecab3078b04e55081c7dd73f31465057d'
held_dep=b'held dependencies\n'
write(d,{'unit.c':old_input,'unit.d':held_dep})
r=run([old,'-MMD','-c','unit.c'],d,settings=strict,status=1)
assert not r.stdout and r.stderr==f'unit.c:2:1: error: {legacy_scope}\n'.encode()
assert (d/'unit.o').read_bytes()==held and (d/'unit.d').read_bytes()==held_dep
(d/'old.err').write_bytes(r.stderr)
simple=admit('former-plain-static',old_input,locate=(b'static int f','unit.c',2,1))
assert text(simple)[3]['info']==3 and list(text(simple)[2])==['f']

# All unsupported plain headers project the predecessor error precisely
# as before. Accepted headers followed by body/use errors get the
# same semantic token as their old explicit-inline twins.
headers=[
 # File-scope scalar data is replayed against the exact historical input in static-data.py.
 ('arrays','@static int x[3];int f(void){return 1;}',0),
 ('prototype','@static int f(int x);',0),
 ('preferred-conflict','int f(void);@static int f(void){return 1;}',1),
 ('prior-local','static inline int f(void){return 1;} @static int f(void){return 2;}',1),
 ('before-attribute','@static __attribute__((unused)) int f(void){return 1;}',0),
 ('after-attribute','@static int f(void) __attribute__((unused)) {return 1;}',1),
 ('array-type','@static int f(int x[2]){return x[0];}',0),
 ('pointer-return','@static int *f(void){return 0;}',0),
 ('unnamed','@static int f(int){return 1;}',1),
 ('void-parameter','@static int f(void x){return 1;}',1),
 ('too-many','@static int f('+','.join('int x'+str(i) for i in range(17))+'){return x0;}',0),
 ('missing-close','@static int f(int x {return x;}',1),
 ('main','@static int main(void){return 1;}',None),
 ('qualifier','@static const int f(void){return 1;}',0),
 ('double-storage','@static extern int f(void){return 1;}',1),
 ('naked','@static',1),
 ('pair-param','struct P{int a,b;};@static int f(struct P s){return s.a;}',0),
 ('pair-result','struct P{int a,b;};@static struct P f(struct P s){return s;}',0),
]
errors=[(name,src,legacy_scope,True,ref_status) for name,src,ref_status in headers]
errors += [
 ('body','static int f(void){return @missing_value;}','unknown variable',False,1),
 ('body-punctuation','static int f(void){return 1+@;}',missing,False,1),
 ('early-use','int f(void){return @g();}\nstatic int g(void){return 1;}',
  'static inline function is not yet visible',False,1),
 ('later-public','static int f(void){return 1;}\nextern int @f(void);',locals_error,False,0),
 ('earlier-lex','int f(void){@float d;return 1;}\nstatic int x;',
  'C keyword outside the implemented grammar',True,0),
 ('earlier-pp','#@error sentinel\nstatic int x;','unsupported preprocessing directive',True,1),
]
for name,source,reason,unchanged,gcc_status in errors:
    pos=source.index('@')
    line=2+source[:pos].count('\n')
    column=pos-source.rfind('\n',0,pos)
    raw=('// header\r\n'+source.replace('@','').replace('\n','\r\n')+'\r\n').encode()
    files={'unit.c':b'#include "bad.h"\r\n','bad.h':raw}
    d=out/name
    write(d,{**files,'unit.o':stock,'unit.d':held_dep})
    opts=['-MMD','-c','unit.c']
    r=run([cli,*opts],d,settings=strict,status=1)
    expect=f'bad.h:{line}:{column}: error: {reason}\n'.encode()
    assert not r.stdout and r.stderr==expect,(name,r.stderr,expect)
    if unchanged:
        r=run([old,*opts],d,settings=strict,status=1)
        assert r.stderr==expect and not r.stdout,(name,r.stderr,expect)
    else:
        marked=inline_twin(source.encode()).decode()
        at=marked.index('@')
        col=at-marked.rfind('\n',0,at)
        b=d/'twin'
        write(b,{'unit.c':files['unit.c'],
                 'bad.h':('// header\r\n'+marked.replace('@','').replace('\n','\r\n')+'\r\n').encode()})
        r=run([old,*opts],b,settings=strict,status=1)
        expected=f'bad.h:{line}:{col}: error: {reason}\n'.encode()
        assert r.stderr==expected and not r.stdout,(name,r.stderr,expected)
        assert not list(b.glob('unit.[od]'))
    assert (d/'unit.o').read_bytes()==stock and (d/'unit.d').read_bytes()==held_dep
    assert not list(d.glob('.cozaic-*.tmp'))
    if gcc_status is not None:
        run([*ref,'-fsyntax-only','unit.c'],d,status=gcc_status)
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file='bad.h',line=line,column=column,reason=reason)))

receipt=dict(fixtures=len(rows),rejects=len(errors),headerRejections=len(headers),
             exactOldRejections=sum(x[3] for x in errors),bodyTwinDiagnostics=sum(not x[3] for x in errors),
             original=sha(original),object=sha(stock),resultWords=66053,exactInlineTwin=True,
             resultSHA=sha(values),changed16Bit=337,oneWordEdit=True,linkOrders=order_count,
             direct=direct+a,oldPlainFuturePositive=True,gcc=version,make='4.4.1')
(out/'manifest.json').write_text(json.dumps(rows,indent=2)+'\n')
(out/'links.json').write_text(json.dumps(links,indent=2)+'\n')
(out/'native.json').write_text(json.dumps(receipt,indent=2)+'\n')
print(json.dumps(receipt))
