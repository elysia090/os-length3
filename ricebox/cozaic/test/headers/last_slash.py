#!/usr/bin/env python3
"""Replay the original word.h reverse search and its three typed operations."""
from argparse import ArgumentParser
from hashlib import sha256
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p=ArgumentParser(description=__doc__)
for name in ('compiler','baseline','reference-root','tokenizer','results'):
    p.add_argument('--'+name,type=Path,required=True)
a=p.parse_args()
cli,old,root,tokenizer,out=(x.resolve() for x in (a.compiler,a.baseline,a.reference_root,a.tokenizer,a.results))
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for key in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES',
            'MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(key,None)
empty={**env,'PATH':''}
linker=env.get('CC_LINKER','cc')
argv=['-MMD','-c','unit.c']
def quote(source):
    return {'unit.c':b'#include "subject.h"\r\n','subject.h':source.replace(b'\n',b'\r\n')}
def digest(raw):
    return sha256(raw).hexdigest()
def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for name,blob in files.items():
        (d/name).write_bytes(blob)
def run(cmd,d=out,*,status=0,options=env):
    d.mkdir(parents=True,exist_ok=True)
    r=subprocess.run([str(x) for x in cmd],cwd=d,env=options,capture_output=True,timeout=30)
    assert r.returncode==status,(cmd,r.returncode,r.stdout,r.stderr)
    return r
def pp(compiler,d,entry='unit.c'):
    r=run([compiler,'-E','-P',entry],d,options=empty)
    assert not r.stderr
    return r.stdout
def tokens(text,d):
    write(d,{'tokens.i':text})
    lines=run([tokenizer,'-fsyntax-only','-x','cpp-output','-Xclang','-dump-tokens','tokens.i'],d).stderr.splitlines()
    assert all(b'\tLoc=<' in row for row in lines)
    return [row.split(b'\t',1)[0] for row in lines if not row.startswith(b'eof ')]

gcc,make=(root/'usr/bin'/name for name in ('gcc','make'))
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror','-march=x86-64']
# Intentional conversions in the independent rank and chosen-edge controls
# are legal but can trigger these GCC style warnings.
ref_compare=['-Wno-sign-compare','-Wno-type-limits']
word=(here.parents[2]/'toolchain/word.h').read_bytes().splitlines(keepends=True)
def extract(*lines):
    return b''.join(word[n-1] for n in lines)
real=extract(10,11,12,14,16,23,*range(28,32),*range(72,81))+\
    b'u32 slash_entry(const u8 *p, u32 n) { return last_slash(p,n); }\n'
assert (len(real),digest(real))==(681,'4bd7441a48b6e19dc9d2d490ff1816b3095af34bd69b0c59a7ad86395b2552c8')
edit=real.replace(b"'/' * ONES",b"'?' * ONES")
assert len(real)==len(edit) and edit!=real
hold=extract(10,12,14,16,23,*range(28,32),*range(82,90))+\
    b'int line_entry(const u8 *p, u32 n) { return line_in(p,n); }\n'
bridge=(here/'last_slash_bridge.c').read_bytes()
rows,links=[],[]
base_dep=b'unit.o: deliberately-held.h\n'
held=b''
width='64-bit integer operation outside scalar transport'
integer='expected an integer value'

def admitted(name,files,*,modes=(),same=False,location=False,reference=True,entry='unit.c'):
    d=out/name
    write(d,files)
    obj=Path(entry).with_suffix('.o').name
    depfile=Path(entry).with_suffix('.d').name
    args=[*argv[:-1],entry]
    dense=pp(cli,d,entry)
    assert dense==pp(old,d,entry),name
    dep=(obj+': '+' '.join(files)+'\n').encode()
    write(d,{'unit.i':dense})
    run([cli,*args],d,options=empty)
    blob=(d/obj).read_bytes()
    assert (d/depfile).read_bytes()==dep
    if same:
        run([old,*args,'-o','old.o','-MT',obj],d,options=empty)
        assert (d/'old.o').read_bytes()==blob and (d/'old.d').read_bytes()==dep
    if reference:
        match=tokens(dense,d)
        assert match==tokens(run([*ref,'-E','-P',entry],d).stdout,d),name
        if name=='original':assert len(match)==210
        for opt in modes:
            run([*ref,*ref_compare,f'-O{opt}',*args,'-MT',obj,'-MF','reference.d','-o',f'gcc{opt}.o'],d)
            assert (d/'reference.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object=obj)
    if entry!='unit.c':row['root']=entry
    if location:
        edge=dense.index(b'i > 8 ? i - 8 : 0;')+len(b'i > 8 ? i - 8 : 0')
        row.update(locate=[edge],locations=[dict(file='subject.h',line=13,column=30)])
    rows.append(row)
    return blob

def refused(d,compiler,files,error,*,fresh=False):
    write(d,files)
    if not fresh:write(d,{'unit.o':held,'unit.d':base_dep})
    where='subject.h' if 'subject.h' in files else 'unit.c'
    l,c,why=error
    r=run([compiler,*argv],d,status=1,options=empty)
    assert not r.stdout and r.stderr==f'{where}:{l}:{c}: error: {why}\n'.encode(),(d,r.stderr,error)
    if fresh:assert not list(d.glob('unit.[od]'))
    else:assert (d/'unit.o').read_bytes()==held and (d/'unit.d').read_bytes()==base_dep
    assert not list(d.glob('.cozaic-*.tmp'))
    return r.stderr

def rejected(name,files,before,after=None):
    after=after or before
    d=out/name
    write(d,{'old.err':refused(d,old,files,before),'new.err':refused(d,cli,files,after)})
    dense=pp(cli,d)
    assert dense==pp(old,d),name
    write(d,{'unit.i':dense})
    l,c,why=after
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file='subject.h' if 'subject.h' in files else 'unit.c',line=l,column=c,reason=why)))

held=admitted('hold',{'unit.c':hold},same=True)
assert digest(held)=='12b197bace58fe3bd185eca60a15baa624b572c097c6f4b7e495f287d592e172'
original={'unit.c':real}
for stem,files in (('original',original),('header',quote(real))):
    with tempfile.TemporaryDirectory(prefix='cozaic-last-slash-old-') as temp:
        fresh=refused(Path(temp),old,files,(13,30,width),fresh=True)
    hist=out/stem/'pre-admission'
    assert fresh==refused(hist,old,files,(13,30,width))
    write(hist,{'old.err':fresh,'unit.i':pp(old,hist)})
obj=admitted('original',original,modes=(0,2))
assert admitted('header',quote(real),location=True)==obj
assert admitted('edited',quote(edit),location=True)!=obj
admitted('bridge',{'unit.c':bridge},modes=(0,2))

def code_of(name):
    path=out/name/'unit.o'
    raw,sections,symbols,rel=read_et_rel(path)
    sec=next(s for s in sections if s['name']=='.text')
    text=section_bytes(raw,sec)
    ops=decode_text(path,text)
    fn={s['name']:s for s in symbols if s['type']==2 and s['section']==sec['index']}
    code={name:[(at,text[at:at+n],op) for at,(n,op) in sorted(ops.items()) if includes(f,at,n)]
          for name,f in fn.items()}
    return text,fn,code,symbols,rel

def kernel(rows,needle):
    i,=[i for i,(_,b,_) in enumerate(rows) if b==needle]
    return i
BSR=b'\x48\x0f\xbd\xc0'
XOR=b'\x34\x3f'
ADD=b'\x48\x03\x85\xf8\xff\xff\xff'
text,fn,code,syms,rel=code_of('original')
assert list(fn)==['ld64','zeros','last_slash','slash_entry'] and not rel
assert [(s['name'],s['bind']) for s in syms if s['type']==2]==[
    ('ld64',0),('zeros',0),('last_slash',0),('slash_entry',1)]
last=code['last_slash']
off=kernel(last,ADD)
bit=kernel(last,BSR)
assert last[off-1][1]==b'\x48\x8b\x85\xe0\xff\xff\xff'
assert last[bit+1][1]==XOR
assert last[bit][2]=='bsr rax,rax' and last[bit+1][2]=='xor al,0x3f'
assert last[bit+2][1]==b'\x59' and last[bit+3][1]==b'\x29\xc1' # still unfused 63-X
calls=lambda name:[at+5+int.from_bytes(b[1:],'little',signed=True)
                   for at,b,_ in code[name] if len(b)==5 and b[0]==0xe8]
assert calls('last_slash')==[fn['ld64']['value'],fn['zeros']['value']]
assert calls('slash_entry')==[fn['last_slash']['value']]
_,_,bridge_code,bridge_syms,bridge_rel=code_of('bridge')
for name,needle in (('slash_clz64_signed',b'\x48\x63\xc0'),('slash_clz64_unsigned',b'\x89\xc0')):
    ins=bridge_code[name]
    i=kernel(ins,BSR)
    assert ins[i-1][1]==needle and ins[i+1][1]==XOR
for name,needle in (('slash_choose_signed',b'\x48\x63\xc0'),('slash_choose_unsigned',b'\x89\xc0')):
    ins=bridge_code[name]
    i=kernel(ins,needle)
    assert ins[i-1][1][0]==0xe8 and ins[i+1][1][0]==0xe9
    assert any(b==b'\x48\x85\xc0' for _,b,_ in ins)
for name,op in (('slash_choose_rank','setb al'),('slash_choose_long','setl al')):
    assert sum(s==op for _,_,s in bridge_code[name])==1
for name in ('slash_offset_const','slash_offset_mut'):
    ins=bridge_code[name]
    i=kernel(ins,ADD)
    assert ins[i-1][1][0]==0xe8
assert '4889442430' in [b.hex() for _,b,_ in bridge_code['slash_offset_const']]
assert all(info&0xffffffff==4 and add==-4 and
           bridge_syms[info>>32]['name'] in ('slash_i','slash_u','slash_l','slash_w','slash_gate','slash_inspect','slash_inspect_mut')
           for _,info,add in bridge_rel)

driver='driver.o'
expected=b'39081 defined last-slash cases, 2048 typed choices, 134 signed offsets, 1088 CLZ/effect cases\n'
run([*ref,'-O2','-c',here/'last_slash_driver.c','-o',driver])
write(out,{'expected.stdout':expected})
def link(name,subject,aux,*,args=(),status=0):
    exe=out/('app-'+name)
    parts=[subject,aux]
    run([linker,driver,*['/'.join(x) for x in parts],'-o',exe])
    r=run([exe,*args],status=status)
    assert not r.stderr and r.stdout==(b'' if status else expected),name
    if any(f=='unit.o' for _,f in parts):
        links.append(dict(name=name,parts=parts,args=args,status=status))
for x,y in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    link(f'{x}-{y}',('original',x),('bridge',y))
link('edit',('edited','unit.o'),('bridge','unit.o'),args=('edited',))
link('defined-mutation',('edited','unit.o'),('bridge','unit.o'),status=5)
wrong_mask=real.replace(b' & (~0ull >> (64 - 8 * (i - s)))',b'')
assert wrong_mask!=real
admitted('wrong-mask',{'unit.c':wrong_mask},modes=(2,))
link('wrong-mask',('wrong-mask','unit.o'),('bridge','unit.o'),status=5)
link('wrong-mask-reference',('wrong-mask','gcc2.o'),('bridge','gcc2.o'),status=5)

with tempfile.TemporaryDirectory(prefix='cozaic-last-slash-') as tmp:
    d=Path(tmp)
    write(d,{**quote(real),'bridge.c':bridge,driver:(out/driver).read_bytes()})
    (d/'Makefile').write_text('''app: unit.o bridge.o driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d bridge.d
''')
    for f in d.iterdir():os.utime(f,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app',f'COZAIC={cli}',f'LINKER={linker}']
    products=('app','unit.o','bridge.o','driver.o')
    run(cmd,d)
    assert run(['./app'],d).stdout==expected
    for ep,changed in ((1700000001,True),(1700000003,False)):
        for name in products:os.utime(d/name,(ep,ep))
        run([*cmd,'-q'],d)
        write(d,{'subject.h':quote(edit if changed else real)['subject.h']})
        os.utime(d/'subject.h',(ep+1,ep+1))
        run([*cmd,'-q'],d,status=1)
        run(cmd,d)
        run([*cmd,'-q'],d)
        assert run(['./app',*(['edited'] if changed else [])],d).stdout==expected
        assert {n for n in products if (d/n).stat().st_mtime_ns!=ep*10**9}=={'app','unit.o'}
        assert (d/'unit.d').read_bytes()==b'unit.o: unit.c subject.h\n'
        assert (d/'unit.o').read_bytes()==(out/('edited' if changed else 'original')/'unit.o').read_bytes()

# Exact predecessor controls; the reserved spellings here are not GCC
# portability assertions.
legacy={
    'old-dword-choice':b'long f(long c,int a,unsigned b){return c?a:b;}\n',
    'old-dword-rightassoc':b'int f(int c,int a,int b,int d){return c?a:c?b:d;}\n',
    'old-preview-ctz':b'int f(unsigned a){return __builtin_ctz(a); }\n',
    'old-preview-memcpy':b'unsigned long f(const unsigned char *s){unsigned long y;__builtin_memcpy(&y,s,8);return y;}\n',
    'old-u32-offset':b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,unsigned n){return sink(p+n);}\n',
    'ordinary-public':b'int __builtin_clzll(int,int);\nint f(int x){return __builtin_clzll(x,x);}\n',
    'ordinary-private':b'static inline int __builtin_clzll(int x){return x;}\nint f(int x){return __builtin_clzll(x);}\n',
    'ordinary-macro':b'#define __builtin_clzll(v) ((v)&7)\nint f(int x){return __builtin_clzll(x);}\n',
    'ordinary-prefix':b'int __builtin_clzllx(int);\nint f(int x){return __builtin_clzllx(x);}\n',
    'choice-pp-not-touched':b'#if 1?2L:0\nint f(int x){return x;}\n#endif\n'
}
for name,source in legacy.items():
    admitted(name,{'unit.c':source},same=True,reference=False)

unknown='unknown function'
new=(
    ('choice-signed',
     b'int f(int c,int x,long n){return c?x:n;}\n', (1,39,width)),
    ('choice-unsigned',
     b'int f(int c,unsigned x,long n){return c?n:x;}\n', (1,44,width)),
    ('choice-two-wide',
     b'unsigned long f(int p,long long a,unsigned long b){return p?a:b;}\n', (1,64,width)),
    ('offset-long',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink(p+n);}\n', (3,42,integer)),
    ('offset-long-computed',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink(p+(n+1));}\n', (3,46,integer)),
    ('clz-scalar',
     b'int f(unsigned long long a){return __builtin_clzll(a);}\n', (1,36,unknown)),
    ('clz-macro-alias',
     b'#define LEADING __builtin_clzll\nint f(unsigned long long a){return LEADING(a);}\n', (2,36,unknown)),
    ('ctz-other-width',
     b'int f(unsigned long long a){return __builtin_ctzll(a);}\n', (1,36,unknown)),
)
for name,source,before in new:
    files={'unit.c':source}
    hist=out/name/'pre-admission'
    write(hist,{'old.err':refused(hist,old,files,before),'unit.i':pp(old,hist)})
    if name=='ctz-other-width':
        admitted(name,files,modes=(0,2))
        d=out/name
        write(d,{'ctz64-driver.c':b'''int f(unsigned long long);
int main(void){return f(8ULL)!=3 || f(1ULL<<63)!=63 || f(1ULL<<32)!=32;}
'''})
        run([*ref,'-O2','-c','ctz64-driver.c'],d)
        for part in ('unit.o','gcc0.o','gcc2.o'):
            run([linker,'ctz64-driver.o',part,'-o','ctz64-proof'],d)
            run(['./ctz64-proof'],d)
        rows[-1]['driver']='ctz64-driver.o'
    else:
        admitted(name,files)

rejects=(
    ('choice-ptr-arm',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return n?n:p;}\n', (3,39,width)),
    ('choice-ptr-cond',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return p?n:n;}\n', (3,36,integer)),
    ('choice-narrow-arm',
     b'long f(int x,long l,unsigned short w){return x?l:w;}\n', (1,51,width)),
    ('choice-void-arm',
     b'void effect(void);\nlong f(int x,long l){return x?effect():l;}\n', (2,41,integer)),
    ('choice-aggregate-arm',
     b'struct Pair {int a,b;};\nlong f(int x,long l,struct Pair p){return x?l:p;}\n', (2,48,width)),
    ('choice-bad-arm',
     b'long f(int x,long l){return x?l:();}\n', (1,34,'unsupported or missing expression')),
    ('choice-bad-colon',
     b'long f(int x,long l){return x?l;}\n', (1,32,'expected : in conditional')),
    ('choice-nonlvalue',
     b'long f(long a,long b,int p){(p?a:b)=3;return a;}\n', (1,35,width),
     (1,38,'assignment needs a writable lvalue')),
    ('offset-unsigned-long',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,unsigned long n){return sink(p+n);}\n', (3,51,integer)),
    ('offset-long-long',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long long n){return sink(p+n);}\n', (3,47,integer)),
    ('offset-int',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,int n){return sink(p+n);}\n', (3,41,integer)),
    ('offset-commuted',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink(n+p);}\n', (3,42,integer)),
    ('offset-minus',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink(p-n);}\n', (3,42,integer)),
    ('offset-chain',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink(p+n+1);}\n', (3,42,integer)),
    ('offset-whole-parens',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return sink((p+n));}\n', (3,43,integer)),
    ('offset-raw',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return p+n;}\n', (3,37,integer)),
    ('offset-wrong-formal',
     b'typedef unsigned char u8;\nint other(u8 *);\nint f(const u8 *p,long n){return other(p+n);}\n', (3,43,integer)),
    ('offset-plain-char',
     b'int other(const char *);\nint f(const char *p,long n){return other(p+n);}\n', (2,45,integer)),
    ('offset-before-formal',
     b'typedef unsigned char u8;\nint f(const u8 *p,long n){return sink(p+n);}\nint sink(const u8 *);\n', (2,42,integer)),
    ('offset-existing-subscript',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p,long n){return p[n];}\n', (3,37,'byte read requires an unsigned int index')),
    ('clz-other-width',
     b'int f(unsigned long long a){return __builtin_clzl(a);}\n', (1,36,unknown)),
    ('clz-typo',
     b'int f(unsigned long long a){return __builtin_clzllx(a);}\n', (1,36,unknown)),
    ('clz-same-length-typo',
     b'int f(unsigned long long a){return __builtin_clzlx(a); }\n', (1,36,unknown)),
    ('clz-bare',
     b'int f(void){return __builtin_clzll;}\n', (1,20,'unknown variable')),
    ('clz-local',
     b'int f(int __builtin_clzll){return __builtin_clzll(1);}\n', (1,35,'a local scalar cannot be called')),
    ('clz-data',
     b'int __builtin_clzll = 7;\nint f(void){return __builtin_clzll(1);}\n', (2,20,unknown)),
    ('clz-typedef',
     b'typedef int __builtin_clzll;\nint f(void){return __builtin_clzll(1);}\n', (2,20,unknown)),
    ('clz-enum',
     b'enum {__builtin_clzll=3};\nint f(void){return __builtin_clzll(1);}\n', (2,20,unknown)),
    ('clz-before-local',
     b'int f(void){return __builtin_clzll(1);}\nstatic int __builtin_clzll(int a){return a;}\n', (1,20,'static inline function is not yet visible')),
    ('clz-empty',
     b'int f(void){return __builtin_clzll();}\n', (1,20,unknown),
     (1,20,'__builtin_clzll requires exactly one argument')),
    ('clz-too-many',
     b'int f(int a){return __builtin_clzll(a,a);}\n', (1,21,unknown),
     (1,21,'__builtin_clzll requires exactly one argument')),
    ('clz-unterminated',
     b'int f(int a){return __builtin_clzll(a;}\n', (1,21,unknown),
     (1,38,'expected ) after builtin argument')),
    ('clz-void',
     b'void g(void);\nint f(void){return __builtin_clzll(g());}\n', (2,20,unknown),
     (2,20,'__builtin_clzll requires an integer argument')),
    ('clz-pointer',
     b'typedef unsigned char u8;\nint sink(const u8 *);\nint f(const u8 *p){return __builtin_clzll(p);}\n', (3,27,unknown),
     (3,27,'__builtin_clzll requires an integer argument')),
    ('clz-narrow',
     b'int f(unsigned short p){return __builtin_clzll(p);}\n', (1,32,unknown),
     (1,32,'__builtin_clzll requires an integer argument')),
    ('clz-aggregate',
     b'struct Pair {int a,b;};\nint f(struct Pair p){return __builtin_clzll(p);}\n', (2,29,unknown),
     (2,29,'__builtin_clzll requires an integer argument')),
)
for name,source,before,*after in rejects:
    files=quote(source) if name=='offset-chain' else {'unit.c':source}
    rejected(name,files,before,*after)

# Keep the byte-exact former transport and truth boundary fixtures, with
# their original input names and previous output ownership.
legacy_entry='boundary.c'
legacy_args=['-MMD','-c',legacy_entry]
legacy_cases=(
    ('transport-choice',
     {'boundary.c':b'#include "boundary.h"\n',
      'boundary.h':b'// preceding line\r\nlong f(int q,long x){return q?x:1;}\r\n'},
     {'boundary.h':b'int ok(void){return 1;}\n'},
     'boundary.h:2:34',
     b'long f(int,long);\nint main(void){return f(0,-0x100000001L)!=1L || '
     b'f(1,-0x100000001L)!=-0x100000001L || f(-1,0x300000000L)!=0x300000000L;}\n'),
    ('truth-choice',
     {'boundary.c':b'long f(long q,long a){return q?a:0;}\n'},
     {'boundary.c':b'int f(void){return 17;}\n'},
     'boundary.c:1:35',
     b'long f(long,long);\nint main(void){return f(0,0x300000000L)!=0L || '
     b'f(0x100000000L,-0x100000001L)!=-0x100000001L || f(-1,0x300000000L)!=0x300000000L;}\n'),
)
for name,files,seed,origin,control in legacy_cases:
    hist=out/name/'pre-admission'
    write(hist,{**files,**seed})
    run([old,*legacy_args],hist,options=empty)
    retained=[(hist/f).read_bytes() for f in ('boundary.o','boundary.d')]
    write(hist,files)
    past=run([old,*legacy_args],hist,options=empty,status=1)
    assert not past.stdout and past.stderr==f'{origin}: error: {width}\n'.encode()
    assert retained==[(hist/f).read_bytes() for f in ('boundary.o','boundary.d')]
    write(hist,{'old.err':past.stderr,'unit.i':pp(old,hist,legacy_entry)})
    admitted(name,files,modes=(0,2),entry=legacy_entry)
    d=out/name
    write(d,{'choice-driver.c':control})
    run([*ref,'-O2','-c','choice-driver.c','-o','choice-driver.o'],d)
    for part in ('boundary.o','gcc0.o','gcc2.o'):
        run([linker,'choice-driver.o',part,'-o','typed-choice-check'],d)
        run(['./typed-choice-check'],d)
    rows[-1]['driver']='choice-driver.o'

archived=sum(len(row)==4 for row in rejects)
report=dict(originalBytes=len(real),rawSHA=digest(real),ppTokens=210,elfBytes=len(obj),textBytes=len(text),
            objectSHA=digest(obj),offsetAddress=last[off][0],offsetBytes=len(last[off][1]),
            clzAddress=last[bit][0],clzBytes=len(BSR)+len(XOR),clzInstructions=2,localCalls=3,relocations=0,
            definedSlash=39081,typedChoices=2048,sameArrayOffsets=134,clzEffects=1088,
            fixtures=len(rows),oldExactRejections=len(rejects)-archived,
            archivedRejections=archived,archivedAdmissions=len(new)+2+len(legacy_cases),workerLinks=len(links)+len(legacy_cases)+1,
            linkMatrix=9,pureGcc=4,selectiveMake=True,definedMutation=True)
for k,v in [('manifest',rows),('links',links),('native',report)]:
    write(out,{k+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(report))
