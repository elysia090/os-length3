#!/usr/bin/env python3
"""Replay the original eq/eqi loops and their bounded comma/update forms."""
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
real=extract(10,12,14,16,23,*range(54,61),*range(46,51),*range(65,70))+(
    b'int eq_entry(const u8 *a, const u8 *b, u32 n) { return eq(a,b,n); }\n'
    b'int eqi_entry(const u8 *a, const u8 *b, u32 n) { return eqi(a,b,n); }\n')
assert (len(real),digest(real))==(1039,'6d25741b0cdfce1c7a307a20cd7c530d3688221fabd852224a1cdb6271f8cbac')
edit=real.replace(b"(0x80 - 'A') * ONES",b"(0x80 - 'B') * ONES")
assert len(real)==len(edit) and edit!=real
hold=extract(10,11,12,14,16,23,*range(28,32),*range(72,81))+\
    b'u32 slash_entry(const u8 *p, u32 n) { return last_slash(p,n); }\n'
bridge=(here/'for_update_bridge.c').read_bytes()
rows,links=[],[]
base_dep=b'unit.o: deliberately-held.h\n'
held=b''
tail='invalid for update'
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
        if name=='original':assert len(match)==348
        for opt in modes:
            run([*ref,f'-O{opt}',*argv,'-MT','unit.o','-MF','reference.d','-o',f'gcc{opt}.o'],d)
            assert (d/'reference.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if location:
        edge=dense.index(b'n -= 8, a += 8')+len(b'n -= 8')
        row.update(locate=[edge],locations=[dict(file='subject.h',line=14,column=24)])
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
assert digest(held)=='5dbc73d8ec27efc5b654989d1192de511551b396976ede0bd7522e9bacc7149b'
original={'unit.c':real}
for stem,files in (('original',original),('header',quote(real))):
    with tempfile.TemporaryDirectory(prefix='cozaic-for-update-old-') as temp:
        fresh=refused(Path(temp),old,files,(14,24,tail),fresh=True)
    hist=out/stem/'pre-admission'
    assert fresh==refused(hist,old,files,(14,24,tail))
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
RMW_A=b'\x48\x83\x45\xf8\x08'
RMW_B=b'\x48\x83\x45\xf0\x08'
RMW_16=b'\x48\x83\x45\x80\x7f'
text,fn,code,syms,rel=code_of('original')
assert list(fn)==['ld64','lower8','eq','eqi','eq_entry','eqi_entry'] and not rel
assert [(s['name'],s['bind']) for s in syms if s['type']==2]==[
    ('ld64',0),('lower8',0),('eq',0),('eqi',0),('eq_entry',1),('eqi_entry',1)]
def direct(at,b):
    return at+len(b)+int.from_bytes(b[1:],'little',signed=True)
def conditional(at,b):
    return at+len(b)+int.from_bytes(b[2:],'little',signed=True)
def calls(name):
    return [direct(at,b) for at,b,_ in code[name] if len(b)==5 and b[0]==0xe8]
sites=[]
for name,callee_names in (
    ('eq',['ld64']*4),('eqi',['ld64','lower8','ld64']*2),
):
    rows0=code[name]
    i=kernel(rows0,RMW_A)
    assert rows0[i-1][1]==b'\x89\x02' and rows0[i+1][1]==RMW_B
    at,back,_=rows0[i+2]
    assert back[0]==0xe9 and direct(at,back)==fn[name]['value']+31
    calls0=calls(name)
    assert calls0==[fn[k]['value'] for k in callee_names]
    target0=next(conditional(a,b) for a,b,_ in rows0 if a>at and b[:2]==b'\x0f\x85')
    assert max(a for a,b,_ in rows0 if b[0]==0xe8)<target0 # zero remainder skips all tail calls
    sites+=list(a for a,_,_ in rows0[i:i+2])
assert calls('eq_entry')==[fn['eq']['value']] and calls('eqi_entry')==[fn['eqi']['value']]
_,_,bridge_code,bridge_syms,bridge_rel=code_of('bridge')
ins=bridge_code['step_trace']
step=ins[kernel(ins,b'\x48\x83\x45\xf8\x02')][0]
offset=ins[kernel(ins,b'\x48\x03\x85\xf8\xff\xff\xff')][0]
assert step<offset
assert sum(direct(a,b)==step for a,b,_ in ins if b[0]==0xe9)==1 # continue lands at first update
assert sum(b[0]==0xe8 and step<a<offset for a,b,_ in ins)==1 # first marker sees new binding directly
assert [b for _,b,_ in bridge_code['step_single'] if b[:3]==b'\x48\x83\x45']==[b'\x48\x83\x45\xf8\x01']
slot=bridge_code['step_slot16'][kernel(bridge_code['step_slot16'],RMW_16)][0]
assert all(info&0xffffffff==4 and add==-4 and bridge_syms[info>>32]['name']=='eq_record'
           for _,info,add in bridge_rel)

driver='driver.o'
expected=b'36420 defined eq/eqi observations, 197 loop traces, 1469 sequenced address events\n'
run([*ref,'-O2','-c',here/'for_update_driver.c','-o',driver])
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
wrong_loop=real.replace(b', a += 8, b += 8',b'').replace(b', a += 8, k += 8',b'')
assert wrong_loop!=real
wrong=admitted('wrong-loop',{'unit.c':wrong_loop},modes=(2,),same=True)
assert digest(wrong)=='9d2b4803376bda607e6c1b28c43fbc78cf9b4bf0f53383d7416a054aadb01522'
link('wrong-loop',('wrong-loop','unit.o'),('bridge','unit.o'),status=5)
link('wrong-loop-reference',('wrong-loop','gcc2.o'),('bridge','gcc2.o'),status=5)

with tempfile.TemporaryDirectory(prefix='cozaic-for-update-') as tmp:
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
unknown='unknown function'
legacy={
    'old-empty':b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;){n-=1u;}return 1;}\n',
    'old-one-scalar':b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n){}return 1;}\n',
    'old-nested-call-comma':b'typedef unsigned char u8;\nint mark(unsigned,unsigned,const u8 *);\nint f(const u8 *p,unsigned n){for(;n;mark(n,2u,p+1u)){n-=1u;}return 1;}\n',
    'old-declaration-comma':b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(unsigned x=0u,y=1u;x<y;++x){}return 1;}\n',
    'old-parentheses-single':b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;(--n)){}return 1;}\n',
    'old-continue-break':b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n){if(n==1u)break;else continue;}return 1;}\n',
}
for name,source in legacy.items():
    admitted(name,{'unit.c':source},same=True)

new=(
    ('new-two-scalars',
     b'typedef unsigned char u8;\nint f(unsigned n,unsigned x){for(;n;--n,++x){}return 1;}\n', (2,40,tail)),
    ('new-two-calls',
     b'typedef unsigned char u8;\nint mark(unsigned,unsigned,const u8 *);\nint f(const u8 *p,unsigned n){for(;n;mark(n,2u,p),mark(n,3u,p+1u)){n-=1u;}return 1;}\n', (3,50,tail)),
    ('new-one-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=8){n-=1u;}return 1;}\n', (2,42,assign)),
    ('new-steps-after-scalar',
     b'typedef unsigned char u8;\nint f(const u8 *p,const u8 *q,unsigned n){for(;n;n-=1u,p+=8,q+=8){}return 1;}\n', (2,55,tail)),
    ('new-repeat-same-binding',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=2,p+=3){n-=1u;}return 1;}\n', (2,42,assign)),
    ('new-enum-step',
     b'typedef unsigned char u8;\nenum {N=2};\nint f(const u8 *p,unsigned n){for(;n;p+=N){n-=1u;}return 1;}\n', (3,42,assign)),
    ('new-grouped-leaves',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;(p)+=(+127u)){n-=1u;}return 1;}\n', (2,50,assign)),
    ('new-post-step-forward',
     b'typedef unsigned char u8;\nint mark(unsigned,unsigned,const u8 *);\nint f(const u8 *p,unsigned n){for(;n;p+=8,mark(n,3u,p+1u)){n-=1u;}return 1;}\n', (3,42,assign)),
)
for name,source,before in new:
    files={'unit.c':source}
    hist=out/name/'pre-admission'
    write(hist,{'old.err':refused(hist,old,files,before),'unit.i':pp(old,hist)})
    admitted(name,files)

rejects=(
    ('one-zero',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=0){n-=1u;}return 1;}\n', (2,42,assign)),
    ('one-128',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=128){n-=1u;}return 1;}\n', (2,44,assign)),
    ('unsigned-128',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=128u){n-=1u;}return 1;}\n', (2,45,assign)),
    ('one-long',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=8L){n-=1u;}return 1;}\n', (2,43,assign)),
    ('one-negative',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=-1){n-=1u;}return 1;}\n', (2,43,assign)),
    ('one-dynamic',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=n){n-=1u;}return 1;}\n', (2,42,assign)),
    ('one-computed',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=4+4){n-=1u;}return 1;}\n', (2,44,assign)),
    ('one-double-update',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=++n){n-=1u;}return 1;}\n', (2,44,assign)),
    ('one-assignment-value',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;n=(p+=1)){n-=1u;}return 1;}\n', (2,45,assign)),
    ('one-call-value',
     b'typedef unsigned char u8;\nint use(const u8 *);\nint f(const u8 *p,unsigned n){for(;n;use(p+=8)){n-=1u;}return 1;}\n', (3,46,assign)),
    ('one-choice-arm',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;n?p+=1:0){n-=1u;}return 1;}\n', (2,44,assign)),
    ('one-grouped-full-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;(p+=8)){n-=1u;}return 1;}\n', (2,43,assign)),
    ('one-grouped-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;(--n,p+=8)){n-=1u;}return 1;}\n', (2,42,'expected )')),
    ('one-pointer-sub',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p-=1){n-=1u;}return 1;}\n', (2,42,assign)),
    ('one-pointer-inc',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p++){n-=1u;}return 1;}\n', (2,39,'increment needs a writable scalar lvalue')),
    ('one-pointer-assign',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p=p){n-=1u;}return 1;}\n', (2,41,assign)),
    ('one-pointer-difference',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p-p){n-=1u;}return 1;}\n', (2,41,'expected an integer value')),
    ('one-pointer-bare',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p){n-=1u;}return 1;}\n', (2,39,'const unsigned char * values may only be forwarded as call arguments')),
    ('one-mutable-bytes',
     b'typedef unsigned char u8;\nint f(u8 *p,unsigned n){for(;n;p+=8){n-=1u;}return 1;}\n', (2,36,assign)),
    ('one-plain-char',
     b'typedef unsigned char u8;\nint f(const char *p,unsigned n){for(;n;p+=8){n-=1u;}return 1;}\n', (2,44,assign)),
    ('one-computed-pointer',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;(p+1u)+=8){n-=1u;}return 1;}\n', (2,43,'expected an integer value')),
    ('initializer-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(p+=8;n;){n-=1u;}return 1;}\n', (2,39,assign)),
    ('condition-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;p+=8;){n-=1u;}return 1;}\n', (2,40,assign)),
    ('initializer-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(--n,++n;n;){n-=1u;}return 1;}\n', (2,38,'expected first ; in for')),
    ('condition-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n,n;){n-=1u;}return 1;}\n', (2,37,'expected second ; in for')),
    ('ordinary-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){--n,++n;return 0;}\n', (2,34,'expected ; after expression')),
    ('ordinary-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){p+=8;return 0;}\n', (2,35,assign)),
    ('return-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){return n,1;}\n', (2,39,'expected ; after return')),
    ('return-step',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){return p+=8;}\n', (2,42,assign)),
    ('zero-sided-leading-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;,--n){n-=1u;}return 1;}\n', (2,38,'unsupported or missing expression')),
    ('trailing-first-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,){n-=1u;}return 1;}\n', (2,41,tail)),
    ('doubled-first-comma',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,,++n){n-=1u;}return 1;}\n', (2,41,tail)),
    ('two-real-then-trailing',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,++n,){n-=1u;}return 1;}\n', (2,41,tail),
     (2,45,tail)),
    ('old-first-invalid-later-valid',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=128,--n){n-=1u;}return 1;}\n', (2,44,assign)),
    ('new-first-invalid-later-unknown',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;p+=8,unknown()){n-=1u;}return 1;}\n', (2,42,assign),
     (2,43,unknown)),
    ('old-first-unknown-later-valid',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;unknown(),p+=8){n-=1u;}return 1;}\n', (2,38,unknown)),
    ('old-first-valid-later-unknown',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,unknown()){n-=1u;}return 1;}\n', (2,41,tail),
     (2,42,unknown)),
    ('old-first-valid-later-computed-stride',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,p+=n){n-=1u;}return 1;}\n', (2,41,tail),
     (2,46,assign)),
    ('body-failure-stays-first',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){for(;n;--n,p+=8){absent();}return 1;}\n', (2,48,unknown)),
    ('framing-stays-first',
     b'typedef unsigned char u8;\nint mark(unsigned,unsigned,const u8 *);\nint f(const u8 *p,unsigned n){for(;n;mark(n,2u,p){n-=1u;}return 1;}\n', (4,1,'expected ) after loop')),
    ('copy-root-update',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){unsigned long t;for(;n;__builtin_memcpy(&t,p,8))--n;return 0;}\n', (2,54,'fixed byte copy requires a discarded expression statement')),
    ('copy-after-new-item',
     b'typedef unsigned char u8;\nint f(const u8 *p,unsigned n){unsigned long t;for(;n;--n,__builtin_memcpy(&t,p,8)){}return 0;}\n', (2,57,tail),
     (2,58,'fixed byte copy requires a discarded expression statement')),
)
for name,source,before,*after in rejects:
    files=quote(source) if name in ('one-128','old-first-valid-later-computed-stride') else {'unit.c':source}
    rejected(name,files,before,*after)
archived=sum(len(row)==4 for row in rejects)
report=dict(originalBytes=len(real),rawSHA=digest(real),ppTokens=348,elfBytes=len(obj),textBytes=len(text),
            objectSHA=digest(obj),homeUpdates=sites,bytesPerUpdate=5,slot16=slot,localCalls=12,relocations=0,
            definedComparisons=36420,loopTraces=197,addressEvents=1469,
            fixtures=len(rows),oldExactRejections=len(rejects)-archived,archivedRejections=archived,
            archivedAdmissions=len(new)+2,workerLinks=len(links),linkMatrix=9,pureGcc=4,
            selectiveMake=True,definedMutation=True)
for k,v in [('manifest',rows),('links',links),('native',report)]:
    write(out,{k+'.json':(json.dumps(v,indent=2)+'\n').encode()})
print(json.dumps(report))
