#!/usr/bin/env python3
"""Replay the original same and its signed-byte/pointer-statement boundary."""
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
def pp(compiler,d):
    r=run([compiler,'-E','-P','unit.c'],d,options=empty)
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
word=(here.parents[2]/'toolchain/word.h').read_bytes().splitlines(keepends=True)
def extract(*lines):
    return b''.join(word[n-1] for n in lines)
real=extract(*range(40,44))+b'int same_entry(const char *a, const char *b) { return same(a,b); }\n'
assert (len(real),digest(real))==(178,'6ffbbfd6b87b45c323a0e032d0148cb154d85f71cf7bbf0f27dc0b25c45469fb')
edit=real.replace(b'return *a == *b;',b'return *a != *b;')
assert len(real)==len(edit) and edit!=real
hold=extract(10,12,14,16,23,*range(54,61),*range(46,51),*range(65,70))+(
    b'int eq_entry(const u8 *a, const u8 *b, u32 n) { return eq(a,b,n); }\n'
    b'int eqi_entry(const u8 *a, const u8 *b, u32 n) { return eqi(a,b,n); }\n')
bridge=(here/'plain-char-bridge.c').read_bytes()
rows,links=[],[]
base_dep=b'unit.o: deliberately-held.h\n'
held=b''
missing='unsupported or missing expression'
assign='assignment needs a writable lvalue'

def admitted(name,files,*,modes=(),same=False,location=False,reference=True):
    d=out/name
    write(d,files)
    dense=pp(cli,d)
    assert dense==pp(old,d),name
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    write(d,{'unit.i':dense})
    run([cli,*argv],d,options=empty)
    blob=(d/'unit.o').read_bytes()
    assert (d/'unit.d').read_bytes()==dep
    if same:
        run([old,*argv,'-o','old.o','-MT','unit.o'],d,options=empty)
        assert (d/'old.o').read_bytes()==blob and (d/'old.d').read_bytes()==dep
    if reference:
        match=tokens(dense,d)
        assert match==tokens(run([*ref,'-E','-P','unit.c'],d).stdout,d),name
        if name=='original':assert len(match)==64
        for opt in modes:
            run([*ref,f'-O{opt}',*argv,'-MT','unit.o','-MF','reference.d','-o',f'gcc{opt}.o'],d)
            assert (d/'reference.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if location:
        edge=dense.index(b'while (*a &&')+len(b'while (')
        row.update(locate=[edge],locations=[dict(file='subject.h',line=2,column=10)])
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
assert digest(held)=='423041edce79e73769d865a74df7082904557d38e63502bfcf28b7b24469067f'
original={'unit.c':real}
for stem,files in (('original',original),('header',quote(real))):
    with tempfile.TemporaryDirectory(prefix='cozaic-plain-char-old-') as temp:
        fresh=refused(Path(temp),old,files,(2,10,missing),fresh=True)
    hist=out/stem/'pre-admission'
    assert fresh==refused(hist,old,files,(2,10,missing))
    write(hist,{'old.err':fresh,'unit.i':pp(old,hist)})
obj=admitted('original',original,modes=(0,2))
assert admitted('header',quote(real),location=True)==obj
assert admitted('edited',quote(edit),location=True,modes=(2,))!=obj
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
MOVSX=b'\x0f\xbe\x00'
LOAD_A=b'\x48\x8b\x45\xf8'
LOAD_B=b'\x48\x8b\x45\xf0'
INC_A=b'\x48\xff\x45\xf8'
INC_B=b'\x48\xff\x45\xf0'
text,fn,code,syms,rel=code_of('original')
assert list(fn)==['same','same_entry'] and not rel
assert [(s['name'],s['bind']) for s in syms if s['type']==2]==[('same',0),('same_entry',1)]
def direct(at,b):
    return at+len(b)+int.from_bytes(b[1:],'little',signed=True)
def conditional(at,b):
    return at+len(b)+int.from_bytes(b[2:], 'little',signed=True)
def indices(ins,word):
    return [i for i,(_,b,_) in enumerate(ins) if b==word]
core=code['same']
loads=indices(core,MOVSX)
assert len(loads)==5
assert [core[i-1][1] for i in loads]==[LOAD_A,LOAD_A,LOAD_B,LOAD_A,LOAD_B]
assert all(core[i][2]=='movsx eax,BYTE PTR [rax]' for i in loads)
first=kernel(core,INC_A)
assert core[first+1][1]==INC_B
at,back,_=core[first+2]
assert back[0]==0xe9 and direct(at,back)==core[loads[0]-1][0]
branches=[]
for i,(address,raw,_) in enumerate(core):
    if raw[:2]!=b'\x0f\x84':continue
    assert core[i-1][1]==b'\x85\xc0' and core[i-1][0]+2==address
    branches.append((address,conditional(address,raw)))
assert len(branches)==2 and branches[-1][1]>at
link_at,call,_=next(row for row in code['same_entry'] if row[1][0]==0xe8)
assert direct(link_at,call)==fn['same']['value']
_,_,bridge_code,bridge_syms,bridge_rel=code_of('bridge')
for name in ('read_int','read_neg','read_long','read_unsigned_view','read_truth','read_after_step'):
    rows0=bridge_code[name]
    ix=kernel(rows0,MOVSX)
    assert rows0[ix-1][1]==LOAD_A
    widening=b'\x48\x63\xc0'
    assert (rows0[ix+1][1]==widening)==(name=='read_long')
    if name=='read_after_step':assert rows0[ix-2][1]==INC_A
rows16=bridge_code['read_step_slot16']
idx16=kernel(rows16,b'\x48\xff\x45\x80')
assert [b for _,b,_ in rows16[idx16:idx16+3]]==[b'\x48\xff\x45\x80',b'\x48\x8b\x45\x80',MOVSX]
assert [b for _,b,_ in bridge_code['step_twice'] if b[:3]==INC_A[:3]]==[INC_A,INC_A]
assert [b for _,b,_ in bridge_code['step_if'] if b[:3]==INC_A[:3]]==[INC_A,INC_B,INC_B]
assert [b for _,b,_ in bridge_code['step_loop'] if b[:3]==INC_A[:3]]==[INC_A,INC_B]
assert all(info&0xffffffff==4 and add==-4 and bridge_syms[info>>32]['name']=='same_record'
           for _,info,add in bridge_rel)

driver='driver.o'
expected=b'6438 defined NUL-string comparisons, 1536 signed value checks, 22 private step traces\n'
run([*ref,'-O2','-c',here/'plain-char-driver.c','-o',driver])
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
# The same-length valid comparison edit must change the typed result.
link('edit',('edited','unit.o'),('bridge','unit.o'),args=('edited',))
link('defined-mutation',('edited','unit.o'),('bridge','unit.o'),status=5)
link('reference-edit',('edited','gcc2.o'),('bridge','gcc2.o'),args=('edited',))
link('reference-wrong-mode',('edited','gcc2.o'),('bridge','gcc2.o'),status=5)

with tempfile.TemporaryDirectory(prefix='cozaic-plain-char-') as tmp:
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

# Exact predecessor controls and separately identified admission boundaries.
increment='increment needs a writable scalar lvalue'
legacy={
    'keep-plain-call':b'int sink(const char *);\nint f(const char *p){return sink(p);}\n',
    'keep-index-int':b'int f(const unsigned char *p,unsigned i){return p[i];}\n',
    'keep-index-wide':b'long f(const unsigned char *p,unsigned i){return p[i];}\n',
    'keep-index-unsignedcast':b'unsigned long f(const unsigned char *p,unsigned i){return (unsigned)p[i];}\n',
    'keep-old-eq-step':b'int f(const unsigned char *p,unsigned i){for(;i;--i,p+=1){}return 0;}\n',
    'keep-scalar-post':b'int f(int i){i++;return i;}\n',
    'keep-copy-root':b'int f(const char *p,const unsigned char *s){unsigned long v;__builtin_memcpy(&v,s,8);return 1;}\n',
}
for name,source in legacy.items():
    admitted(name,{'unit.c':source},same=True)

new=(
    ('new-int',
     b'int f(const char *p){return *p;}\n', (1,29,missing)),
    ('new-wide',
     b'long f(const char *p){return *p;}\n', (1,30,missing)),
    ('new-unsignedcast',
     b'unsigned long f(const char *p){return (unsigned)*p;}\n', (1,49,missing)),
    ('new-negative',
     b'int f(const char *p){return *p<0;}\n', (1,29,missing)),
    ('new-truth',
     b'int f(const char *p){if(!*p)return 1;return 2;}\n', (1,26,missing)),
    ('new-operand-group',
     b'int f(const char *p){return (*p)==7;}\n', (1,30,missing)),
    ('new-one-step',
     b'int f(const char *p){p++;return 0;}\n', (1,23,increment)),
    ('new-two-steps',
     b'int f(const char *p,const char *q){p++,q++;return 0;}\n', (1,37,increment)),
    ('new-different-statements',
     b'int f(const char *p){p++;return *p;}\n', (1,23,increment)),
    ('new-twice-one-binding',
     b'int sink(const char *);\nint f(const char *p){p++,p++;return sink(p);}\n', (2,23,increment)),
)
plus=b'int f(const char *p){return +*p;}\n'
new+=(('new-unary-plus-value',plus,(1,plus.rindex(b'*')+1,missing)),)
for name,source,before in new:
    files={'unit.c':source}
    hist=out/name/'pre-admission'
    write(hist,{'old.err':refused(hist,old,files,before),'unit.i':pp(old,hist)})
    admitted(name,files)

assert (out/'new-unary-plus-value/unit.o').read_bytes()==(out/'new-int/unit.o').read_bytes()
no_value='plain char read requires an integer value context'
rejects=(
    ('discard-grouped-read',b'int f(const char *p){(*p);return 0;}\n',(1,23,missing),(1,26,no_value)),
    ('discard-promotion-read',b'int f(const char *p){+*p;return 0;}\n',(1,23,missing),(1,25,no_value)),
    ('read-other-type',
     b'int f(const unsigned char *p,unsigned i){return *p;}\n', (1,49,missing)),
    ('read-mutable',
     b'int f(unsigned char *p){return *p;}\n', (1,32,missing)),
    ('read-shadow',
     b'int f(const char *p){{int p=1;return *p;}}\n', (1,38,missing)),
    ('read-unknown',
     b'int f(const char *p){return *absent;}\n', (1,29,missing)),
    ('read-grouped-ptr',
     b'int f(const char *p){return *(p);}\n', (1,29,missing)),
    ('read-post-operand',
     b'int f(const char *p){return *p++;}\n', (1,29,missing)),
    ('read-double-star',
     b'int f(const char *p){return **p;}\n', (1,29,missing)),
    ('read-starts-call',
     b'int f(const char *p){return *p();}\n', (1,29,missing)),
    ('read-subscript-operand',
     b'int f(const char *p){return *p[0u];}\n', (1,29,missing)),
    ('read-member-operand',
     b'int f(const char *p){return *p.a;}\n', (1,29,missing)),
    ('read-address',
     b'int f(const char *p){return &*p==p;}\n', (1,29,missing)),
    ('read-sizeof',
     b'int f(const char *p){return sizeof *p;}\n', (1,29,'C keyword outside the implemented grammar')),
    ('read-existing-plain-index',
     b'int f(const char *p){return p[0u];}\n', (1,30,'expected an integer value')),
    ('read-other-nominal',
     b'int sink(const char *);\nint f(const char *p){return sink(*p);}\n', (2,34,missing),
     (2,36,'expected matching const char * argument')),
    ('read-as-lhs',
     b'int f(const char *p){*p=1;return 0;}\n', (1,22,missing),
     (1,26,assign)),
    ('read-as-change',
     b'int f(const char *p){return (*p)++;}\n', (1,30,missing),
     (1,33,increment)),
    ('read-as-discard',
     b'int f(const char *p){*p;return 0;}\n', (1,22,missing),
     (1,24,'plain char read requires an integer value context')),
    ('read-as-copy-place',
     b'int f(const char *p){unsigned long v;__builtin_memcpy(&v,*p,8);return 0;}\n', (1,58,'fixed byte copy requires a const unsigned char * parameter')),
    ('post-prefix',
     b'int f(const char *p){++p;return 0;}\n', (1,25,'expected an integer value')),
    ('post-decrement',
     b'int f(const char *p){p--;return 0;}\n', (1,23,increment)),
    ('post-as-value',
     b'int f(const char *p){return p++;}\n', (1,30,increment)),
    ('post-in-condition',
     b'int f(const char *p){if(p++)return 1;return 0;}\n', (1,26,increment)),
    ('post-in-for-update',
     b'int f(const char *p,unsigned i){for(;i;--i,p++){}return 0;}\n', (1,45,increment)),
    ('post-grouped-var',
     b'int f(const char *p){(p)++;return 0;}\n', (1,25,increment)),
    ('post-grouped-all',
     b'int f(const char *p){(p++);return 0;}\n', (1,24,increment)),
    ('post-missing-tail',
     b'int f(const char *p){p++}\n', (1,23,increment)),
    ('post-unconsumed-tail',
     b'int f(const char *p){p+++1;return 0;}\n', (1,23,increment)),
    ('post-other-type',
     b'int f(const unsigned char *p,unsigned i){p++;return 0;}\n', (1,43,increment)),
    ('post-nested-call',
     b'int sink(const char *);\nint f(const char *p){return sink(p++);}\n', (2,35,increment)),
    ('post-holds-old-ptr-add',
     b'int sink(const char *);\nint f(const char *p){return sink(p+1u);}\n', (2,38,'expected an integer value')),
    ('post-ordinary-comma',
     b'int f(int i,int j){i++,j++;return i;}\n', (1,23,'expected ; after expression')),
    ('post-target-second',
     b'int f(const char *p,int i){i++,p++;return i;}\n', (1,31,'expected ; after expression')),
    ('post-scalar-second',
     b'int f(const char *p,int i){p++,i++;return i;}\n', (1,29,increment),
     (1,32,'expected discarded const char * postincrement')),
    ('post-uchar-second',
     b'int f(const char *p,const unsigned char *s){p++,s++;return 0;}\n', (1,46,increment),
     (1,50,increment)),
    ('post-copy-first',
     b'int f(const char *p,const unsigned char *s){unsigned long v;__builtin_memcpy(&v,s,8),p++;return 0;}\n', (1,85,'expected ; after expression')),
    ('post-copy-second',
     b'int f(const char *p,const unsigned char *s){unsigned long v;p++,__builtin_memcpy(&v,s,8);return 0;}\n', (1,62,increment),
     (1,65,'expected discarded const char * postincrement')),
    ('post-doubled',
     b'int f(const char *p){p++,,p++;return 0;}\n', (1,23,increment),
     (1,26,missing)),
    ('post-trailing',
     b'int f(const char *p){p++,;return 0;}\n', (1,23,increment),
     (1,26,missing)),
    ('read-no-operand',b'int f(const char *p){return *;}\n',(1,29,missing)),
)
for name,source,before,*after in rejects:
    files=quote(source) if name in ('read-post-operand','post-copy-second') else {'unit.c':source}
    rejected(name,files,before,*after)
# Keep the old +=1 immediate ADD packet exactly, not the new INC packet.
assert b'\x48\x83\x45\xf8\x01' in (out/'keep-old-eq-step/unit.o').read_bytes()
archived=sum(len(row)==4 for row in rejects)
report=dict(originalBytes=len(real),rawSHA=digest(real),ppTokens=64,elfBytes=len(obj),textBytes=len(text),
            objectSHA=digest(obj),homeUpdates=[core[first][0],core[first+1][0]],bytesPerUpdate=4,
            signedReads=[core[i][0] for i in loads],bytesPerRead=7,flagsBranches=branches,
            slot16=rows16[idx16][0],localCalls=1,relocations=0,
            definedComparisons=6438,signedViews=1536,stepTraces=22,
            fixtures=len(rows),oldExactRejections=len(rejects)-archived,archivedRejections=archived,
            archivedAdmissions=len(new)+2,workerLinks=len(links),linkMatrix=9,pureGcc=4,
            selectiveMake=True,definedMutation=True)
for k,v in [('manifest',rows),('links',links),('native',report)]:
    write(out,{k+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(report))
