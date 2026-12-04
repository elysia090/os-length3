#!/usr/bin/env python3
"""Initialized const scalars: actual word.h routines, no new value representation."""
import argparse
import hashlib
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
for name in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=True)
a = p.parse_args()
cli, old, root, out = [getattr(a,k).resolve() for k in ('compiler','baseline','reference_root','results')]
out.mkdir(exist_ok=True,parents=True)
env = {**os.environ, 'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
          'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(k,None)
strict = {**env,'PATH':''}


def run(args, cwd=out, *, status=0, settings=env):
    r = subprocess.run(list(map(str,args)),cwd=cwd,env=settings,capture_output=True,timeout=30)
    assert r.returncode==status,(args,r.returncode,r.stdout,r.stderr)
    return r


def digest(blob):
    return hashlib.sha256(blob).hexdigest()


def write(d, files):
    for k,data in files.items():
        path=d/k
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_bytes(data)


gcc=root/'usr/bin/gcc'
make=root/'usr/bin/make'
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-O0','-fno-inline','-fkeep-inline-functions']
ld=env.get('CC_LINKER','cc')
rows=[]
equal = {}


def admit(name, src, supplied=None):
    d=out/name
    files={'unit.c':src,**(supplied or {})}
    write(d,files)
    args=['-E','-P','unit.c']
    pp=run([cli,*args],d,settings=strict).stdout
    assert pp==run([old,*args],d,settings=strict).stdout
    (d/'unit.i').write_bytes(pp)
    run([cli,'-c','unit.c','-MMD'],d,settings=strict)
    run([*ref,'-c','unit.c','-MMD','-MF','gcc.d','-MT','unit.o','-o','gcc.o'],d)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==(d/'gcc.d').read_bytes()==dep
    rows.append(dict(name=name,inputs=list(files),pp='unit.i',object='unit.o'))
    return d


def qualifier_twin(d, original, count):
    # Only the qualifier keyword changes; use spaces so coordinates
    # and physical line count also stay aligned.
    erased,n=re.subn(rb'\bconst(?=[ \t])',b'     ',original)
    assert n==count and len(erased)==len(original)
    (d/'twin.c').write_bytes(erased)
    run([old,'-c','twin.c','-o','old-twin.o'],d,settings=strict)
    run([cli,'-c','twin.c','-o','new-twin.o'],d,settings=strict)
    raw=(d/'unit.o').read_bytes()
    assert raw==(d/'old-twin.o').read_bytes()==(d/'new-twin.o').read_bytes()
    equal[d.name]=digest(raw)


def local_call(d, local):
    raw,sections,symbols,relocs=read_et_rel(d/'unit.o')
    text=next(x for x in sections if x['name']=='.text')
    sym=next(x for x in sections if x['name']=='.symtab')
    assert sym['info']==3 and [x['name'] for x in symbols[2:]]==[local,'entry']
    f,g=symbols[2:]
    assert (f['bind'],g['bind'],f['type'],g['type'],f['section'],g['section'])==(0,1,2,2,text['index'],text['index'])
    assert f['size'] and g['size'] and not relocs
    code=section_bytes(raw,text)
    sites=[at for at,(n,_) in decode_text(d/'unit.o',code).items() if includes(g,at,n) and code[at]==0xe8 and n==5]
    assert len(sites)==1
    at,=sites
    disp,=struct.unpack_from('<i',code,at+1)
    assert at+5+disp==f['value']
    return dict(helper=local,call=at,displacement=disp,callee=f['value'])


word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert len(word)==3908 and digest(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
lines=word.splitlines(keepends=True)
u64,ones,zeros,lower=lines[9],lines[22],b''.join(lines[27:31]),b''.join(lines[53:60])
assert [digest(x) for x in (u64,ones,zeros,lower)]==[
    '2cc8054d3c3ec954b2aaca0bd69ee75a394a153f623e33ec83b08ef1e4b57976',
    '7829e5d78d64341aa5d3b98c600b76f2c6845a687df892786bbc967bbc0af80b',
    '953f21f3d4faab778ca015de9d4b170daa7710c47e9356d4040a0d880c0592bd',
    '1a4b867bcba252ce2f2c63db22269f4afe0eea6697a491db04311b77a4265877']
entry=b'u64 entry(u64 x){return @FUNC@(x);}\n'
lower_src=u64+ones+lower+entry.replace(b'@FUNC@',b'lower8')
zeros_src=u64+zeros+entry.replace(b'@FUNC@',b'zeros')
assert digest(lower_src)=='cbc464ed11b34ed3fd46cf64380437ee481422491d6275e88ddb1b2e4e3d5f78'
assert digest(zeros_src)=='fdbd594d7e32d6e464df9cbfb1e6af92755a7c92d225bb79f51ca8ebb8cfe981'
def link(d, driver, args=()):
    for file in ('unit.o','gcc.o'):
        run([ld,out/(driver+'.o'),file,'-o','app-'+file],d)
        run(['./app-'+file,*args],d)

# Actual original sources, with an independent byte-level oracle for
# all lanes and deterministic mixed inputs. The oracle uses no SWAR.
driver=u64+b'''
u64 entry(u64);
static u64 per_byte(u64 x,int edited){
    u64 value=0;
    for(int lane=0;lane<8;++lane){
        unsigned b=(x>>(8*lane))&255u; unsigned o=0;
#ifdef LOWER
        (void)edited;
        o=b>='A'&&b<='Z'?b+32:b;
#else
        o=b==0?128:0;
        if(edited&&lane==0)o=(b<=1?128:0)|(b%2==0);
#endif
        value|=(u64)o<<(8*lane);
    }
    return value;
}
int main(int argc,char**argv){
    (void)argv; int edited=argc>1;
    u64 base=0x007f805a41f001ffUL;
    for(int lane=0;lane<8;++lane){
        u64 mask=255UL<<(8*lane);
        for(unsigned b=0;b<256;++b){
            u64 x=(base&~mask)|((u64)b<<(8*lane));
            if(entry(x)!=per_byte(x,edited))return 1;
        }
    }
    u64 seed=0x3ad8c01598ac4461UL;
    for(int i=0;i<513;++i){
        seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;
        if(entry(seed)!=per_byte(seed,edited))return 2;
    }
    return 0;
}
'''
write(out,{'word-driver.c':driver})
for name,flag in [('lower8-driver',['-DLOWER']),('zeros-driver',[])]:
    run([*ref,*flag,'-c','word-driver.c','-o',name+'.o'])

shapes=[]
for name,src,line in [('lower8',lower_src,4),('zeros',zeros_src,3)]:
    d=admit(name,src)
    before=run([old,'-c','unit.c','-o','historical.o'],d,status=1,settings=strict)
    assert before.stderr==f'unit.c:{line}:3: error: const-qualified automatic/parameter types outside subset\n'.encode()
    assert not (d/'historical.o').exists()
    qualifier_twin(d,src,1)
    shapes.append(local_call(d,name))
    link(d,name+'-driver')

# Same original extracted bytes fed via a real disposable header;
# only the optional edit changes its low mask on the lowest byte.
root_zero=b'#include "scalar_word.h"\n'+entry.replace(b'@FUNC@',b'zeros')
header=u64+zeros
changed,edits=re.subn(rb'0x7f7f7f7f7f7f7f7full',b'0x7f7f7f7f7f7f7f7eull',header)
assert edits==1 and len(changed)==len(header)
use=admit('zeros-header',root_zero,{'scalar_word.h':header})
edit=admit('zeros-edited',root_zero,{'scalar_word.h':changed})
assert (use/'unit.o').read_bytes()==(out/'zeros/unit.o').read_bytes()!=(edit/'unit.o').read_bytes()
local_call(edit,'zeros')
link(edit,'zeros-driver',['edited'])

with tempfile.TemporaryDirectory(prefix='cozaic-const-make-') as tmp:
    d=Path(tmp)
    write(d,{'unit.c':root_zero,'scalar_word.h':header,'driver.c':driver,
             'other.c':b'int independent(void){return 2;}\n'})
    (d/'Makefile').write_text('''app: unit.o other.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -c -MMD $<
other.o: other.c
	$(COZAIC) -c -MMD $<
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d other.d
''')
    for f in d.iterdir():os.utime(f,(1700000000,1700000000))
    args=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),'LINKER='+ld,
          'REFERENCE='+' '.join(map(str,ref))]
    run(args,d);run(['./app'],d);run([*args,'-q'],d)
    stock=(use/'unit.o').read_bytes()
    assert (d/'unit.o').read_bytes()==stock
    outputs=('app','unit.o','other.o','driver.o')
    for i,data,expected,extra in (
        (1,changed,(edit/'unit.o').read_bytes(),['edited']),
        (3,header,stock,[])):
        epoch=1700000000+i
        for f in outputs:os.utime(d/f,(epoch,epoch))
        file=d/'scalar_word.h'
        file.write_bytes(data);os.utime(file,(epoch+1,epoch+1))
        run([*args,'-q'],d,status=1);run(args,d);run(['./app',*extra],d);run([*args,'-q'],d)
        assert {f for f in outputs if (d/f).stat().st_mtime_ns!=epoch*10**9}=={'unit.o','app'}
        assert (d/'unit.o').read_bytes()==expected and (d/'unit.d').read_bytes()==b'unit.o: unit.c scalar_word.h\n'

# A qualifier-only twin also covers once-only effectful initialization,
# dependency between two declarators, scope/slot restoration in both
# directions (including arrays), and wide scalar calls to pinned GCC.
control=u64+b'''
int supply(int);
u64 wide_peer(u64);
int scopes(int seed){
    const int a=supply(seed), b=supply(a+1);
    int total=0; int x=(int)+a;
    {int a=3; a+=4; total+=a;}
    {const int c=supply(7); total+=c;}
    {int c=9; c+=3; total+=c;}
    {int c[2]; c[1]=5; total+=c[1];}
    {const int c=6; total+=c;}
    {int c[2]; c[0]=8; total+=c[0];}
    int limit=1;
    for(const int limit=b; x<limit; ++x){
        if(x<4)continue;
        total+=x;
    }
    limit+=2;
    return +a+b+total+limit;
}
int parameter(int x){{const int x=3; if(x!=3)return 0;} ++x;return x;}
u64 keep(u64 x){const u64 h=wide_peer(x);return ~h^1ULL;}
'''
control_driver=u64+b'''
int scopes(int),parameter(int); u64 keep(u64);
static int n,wide_n,args[8];
int supply(int v){if(n<8)args[n]=v; ++n; return v+3;}
u64 wide_peer(u64 x){++wide_n;return x^0x1000000000000000UL;}
int main(void){
    if(scopes(0)!=76||n!=3||args[0]!=0||args[1]!=4||args[2]!=7)return 1;
    n=0;
    if(scopes(5)!=109||n!=3||args[0]!=5||args[1]!=9||args[2]!=7)return 2;
    if(parameter(78)!=79)return 3;
    u64 x=0x8123456789abcdefUL;
    if(keep(x)!=(~(x^0x1000000000000000UL)^1ULL)||wide_n!=1)return 4;
    return 0;
}
'''
ranks=[
    ('int','-1073741825'),('unsigned int','0xfedcba98U'),
    ('long','-0x6123456789abcdefL'),('unsigned long','0xa123456789abcdefUL'),
    ('long long','-0x7123456789abcdefLL'),('unsigned long long','0xf123456789abcdefULL'),
]
protos=[];rank_checks=[]
for i,(ty,value) in enumerate(ranks):
    head=f'{ty} rank_{i}({ty} n)'
    control+=(head+'{const '+ty+' r=n;return r;}\n').encode()
    protos.append(head+';')
    rank_checks.append(f'    if(rank_{i}({value})!={value})return 5;')
control_driver=control_driver.replace(b'int main(void){', ('\n'.join(protos)+'\nint main(void){\n'+'\n'.join(rank_checks)).encode())
d=admit('scopes',control);qualifier_twin(d,control,6+len(ranks))
write(out,{'scope-driver.c':control_driver});run([*ref,'-c','scope-driver.c']);link(d,'scope-driver')
vars64=''.join(f'const int v{i}={i};\n' for i in range(96))
full='int capacity(void){\n'+vars64+'return v0+v95;}\n'
d=admit('live-cap',full.encode());qualifier_twin(d,full.encode(),96)
frames='int frame(void){int a[2048],b[2048],c[2048],d[2047];const int x=23;return x;}\n'
d=admit('frame-cap',frames.encode());qualifier_twin(d,frames.encode(),1)

held=(out/'lower8/unit.o').read_bytes()
deps=(out/'lower8/unit.d').read_bytes()
assign='assignment needs a writable lvalue'
update='increment needs a writable scalar lvalue'
prefix='const-qualified automatic/parameter types outside subset'
missing='const local requires an initializer'
capacity='too many live variables'
narrow='narrow integer types are supported only in scalar typedef declarations'
checks=[]
for op in ('=','+=','-=','*=','/=','%=','&=','|=','^=','<<=','>>='):
    checks.append(('assignment-'+op.encode().hex(),f'int f(void){{const int x=9;x{op}2@;return x;}}',
                   assign,1))
checks += [
    ('prefix-inc','int f(void){const int x=3;++x@;return x;}',update,1),
    ('prefix-dec','int f(void){const int x=3;--x@;return x;}',update,1),
    ('postfix-inc','int f(void){const int x=3;x@++;return x;}',update,1),
    ('postfix-dec','int f(void){const int x=3;x@--;return x;}',update,1),
    ('qword-prefix','long f(void){const long x=3;++x@;return x;}',
     '64-bit integer operation outside scalar transport',1),
    ('qword-postfix','long f(void){const long x=3;x@++;return x;}',update,1),
    ('parenthesized','int f(void){const int x=3;(x)=5@;return x;}',assign,1),
    ('unary-plus','int f(void){const int x=3;(+x)=5@;return x;}',assign,1),
    ('chain','int f(void){int y=0;const int x=3;y=x=5@;return y;}',assign,1),
    ('self-init','int f(void){const int x=(x=5@);return x;}',assign,1),
    ('comma-init-write','int f(void){const int x=2,y=(x=5@);return x+y;}',assign,1),
    ('untaken-write','int f(void){const int x=3;if(0)x=5@;return x;}',assign,1),
    ('rhs-first','int f(void){const int x=2;x=@unknown;return x;}','unknown variable',1),
    ('first-missing','int f(void){const int @a;return 0;}',missing,0),
    ('second-missing','int f(void){const int a=1,@b;return a;}',missing,0),
    ('duplicate-old-first','int f(void){int a=1;const int @a;return 0;}','duplicate variable',1),
    ('duplicate-const-first','int f(void){const int a=1;int @a=2;return 0;}','duplicate variable',1),
    ('parameter-root','int f(int a){const int @a=1;return 0;}','duplicate variable',1),
    ('typedef-shadow','typedef int A; int f(void){const int @A=1;return A;}',
     'a typedef name cannot be shadowed in this subset',0),
    ('for-update','int f(void){int i=2;for(const int i=0;i<1;i@++){int i=1;i++;}return i;}',update,1),
    ('for-missing-init','int f(void){for(const int @i;0;){break;}return 0;}',missing,0),
    ('for-body-write','int f(void){for(const int i=0;i<1;){i=1@;}return 0;}',assign,1),
    ('readonly-array','int f(void){const int a@[2];return 0;}','const local arrays are outside subset',0),
    ('readonly-array-init','int f(void){const int a@[2]={1,2};return 0;}','const local arrays are outside subset',0),
    ('readonly-pair','struct P{int a,b;};int f(void){const @struct P a={1,2};return a.a;}',
     'const local requires a scalar integer type',0),
    ('readonly-narrow','typedef unsigned char T;int f(void){const @T a=1;return a;}',narrow,0),
    ('readonly-void','int f(void){const @void v=1;return 0;}',
     'expected int, unsigned int, or declared type name',1),
    ('qualified-param','int f(@const int x){return x;}',prefix,0),
    ('qualified-result','const int @f(void){return 1;}','invalid or conflicting function declaration',0),
    ('qualified-cast','int f(void){return (@const int)1;}',prefix,0),
    ('qualified-typedef','typedef @const int I; int f(void){return 0;}',prefix,0),
    ('qualified-pointer','int f(void){const int @*a;return 0;}','expected variable name',0),
    ('duplicate-prefix','int f(void){const @const int x=1;return x;}',prefix,0),
    ('trailing-const','int f(void){int @const x=1;return x;}','expected variable name',0),
    ('not-an-ice','int f(void){const int n=2;int a[@n];return 0;}','expected constant array length',0),
    ('frame-over',frames.replace('d[2047]','d[2048]').replace('int x=','int @x=').rstrip(),
     'automatic array frame exceeds capacity',0),
    ('live-over','int capacity(void){\n'+''.join(f'const int v{i}={i};\n' for i in range(511))+
     'const int @past=511;return past;}',capacity,0),
]
for name,marked,reason,expected in checks:
    at=marked.index('@')
    line=2+marked[:at].count('\n')
    col=at-marked.rfind('\n',0,at)
    src=('// physical prefix\r\n'+marked.replace('@','').replace('\n','\r\n')+'\r\n').encode()
    d=out/name
    write(d,{'unit.c':src,'unit.o':held,'unit.d':deps})
    got=run([cli,'-c','unit.c','-MMD'],d,status=1,settings=strict)
    assert not got.stdout and got.stderr==f'unit.c:{line}:{col}: error: {reason}\n'.encode(),(name,got.stderr)
    assert held==(d/'unit.o').read_bytes() and deps==(d/'unit.d').read_bytes()
    assert not list(d.glob('.cozaic-*.tmp'))
    run([*ref,'-fsyntax-only','unit.c'],d,status=expected)
    rows.append(dict(name=name,inputs=['unit.c'],phase='object',
                     error=dict(file='unit.c',line=line,column=col,reason=reason)))

(out/'manifest.json').write_text(json.dumps(rows,indent=2)+'\n')
receipt=dict(fixtures=len(rows),positionsRejected=len(checks),scalarRanks=len(ranks),byteLaneTestsPerRoutine=2048,mixedPerRoutine=513,
             exactErasureELFs=equal,localCallShapes=shapes,pinnedGCC=version,
             initializerOrderAndOnce=True,qualifierReuse=True,make='4.4.1',oldObjectOwned=True)
(out/'native.json').write_text(json.dumps(receipt,indent=2)+'\n')
print(json.dumps(receipt))
