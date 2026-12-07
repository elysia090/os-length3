#!/usr/bin/env python3
"""Compile pristine word.h; replay aligned byte cursor and signed difference bounds."""
from argparse import ArgumentParser
from hashlib import sha256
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
held_dep=b'unit.o: deliberately-held.h\n'
manifest,links=[],[]

def sha(blob):
    return sha256(blob).hexdigest()
def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for name,blob in files.items():
        (d/name).write_bytes(blob)
def run(cmd,d=out,*,status=0,options=env):
    d.mkdir(parents=True,exist_ok=True)
    r=subprocess.run([str(x) for x in cmd],cwd=d,env=options,capture_output=True,timeout=30)
    assert r.returncode==status,(cmd,d,r.returncode,r.stdout,r.stderr)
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

gcc,make=(root/'usr/bin'/n for n in ('gcc','make'))
target=run([gcc,'-dumpmachine']).stdout.strip().decode()
version=run([gcc,'-dumpfullversion']).stdout.strip().decode()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror','-march=x86-64']

raw=(here.parents[2]/'toolchain/word.h').read_bytes()
assert (len(raw),sha(raw))==(3908,'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0')
word=raw.splitlines(keepends=True)
entry=b'u64 slen_entry(const char *s) { return slen(s); }\n'
extract=b''.join(word[9:14])+b'\n'+word[15]+b''.join(word[27:31]+word[33:39])+entry
assert (len(extract),sha(extract))==(641,'ae9570dcdd21344f2aff932875c22e1831ec8489e1c73f0af7e633125b98c3ba')
wrappers=b'''#include "word.h"
u64 load64_entry(const u8 *p) { return ld64(p); }
u32 load32_entry(const u8 *p) { return ld32(p); }
u16 load16_entry(const u8 *p) { return ld16(p); }
void store64_entry(u8 *p, u64 v) { st64(p,v); }
void store32_entry(u8 *p, u32 v) { st32(p,v); }
void store16_entry(u8 *p, u16 v) { st16(p,v); }
u64 zeros_entry(u64 v) { return zeros(v); }
int same_entry(const char *a, const char *b) { return same(a,b); }
int eq_entry(const u8 *a, const u8 *b, u32 n) { return eq(a,b,n); }
u64 lower8_entry(u64 v) { return lower8(v); }
void lower_entry(u8 *d, const u8 *s, u32 n) { lower(d,s,n); }
int eqi_entry(const u8 *a, const u8 *b, u32 n) { return eqi(a,b,n); }
u32 slash_entry(const u8 *p, u32 n) { return last_slash(p,n); }
int line_entry(const u8 *p, u32 n) { return line_in(p,n); }
'''
whole={'unit.c':wrappers+entry,'word.h':raw}
blank=word[:]
for i in range(33,39):
    blank[i]=bytes(b if b in (10,13) else 32 for b in blank[i])
control={'unit.c':wrappers,'word.h':b''.join(blank)}
edited_raw=raw.replace(b'(__builtin_ctzll(z) >> 3)',b'(__builtin_ctzll(z) >> 2)')
assert len(edited_raw)==len(raw) and sum(x!=y for x,y in zip(edited_raw,raw))==1
edited={**whole,'word.h':edited_raw}
crlf=lambda raw:raw.replace(b'\n',b'\r\n')
qwhole={k:crlf(v) for k,v in whole.items()}
qstock={'unit.c':b'#include "subject.h"\r\n','subject.h':crlf(extract)}
stock={'unit.c':extract}
bridge={'unit.c':(here/'slen-bridge.c').read_bytes()}

def positive(name,files,*,refs=(),count=0,loc=None,keep=False):
    d=out/name
    write(d,files)
    dense=pp(cli,d)
    assert dense==pp(old,d),name
    write(d,{'unit.i':dense})
    run([cli,*argv],d,options=empty)
    blob=(d/'unit.o').read_bytes()
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==dep
    if keep:
        run([old,*argv,'-MT','unit.o','-o','old.o'],d,options=empty)
        assert (d/'old.o').read_bytes()==blob and (d/'old.d').read_bytes()==dep
    if count or refs:
        got=tokens(dense,d)
        assert got==tokens(run([*ref,'-E','-P','unit.c'],d).stdout,d),name
        if count:assert len(got)==count
        for opt in refs:
            run([*ref,f'-O{opt}',*argv,'-MT','unit.o','-MF','reference.d','-o',f'gcc{opt}.o'],d)
            assert (d/'reference.d').read_bytes()==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if loc:
        file,line=loc
        at=dense.index(b'const u8 *p = (const u8 *)')+len(b'const ')
        row.update(locate=[at],locations=[dict(file=file,line=line,column=9)])
    manifest.append(row)
    return blob

def reject(d,compiler,files,diag,*,hold=None):
    write(d,files)
    if hold is not None:write(d,{'unit.o':hold,'unit.d':held_dep})
    r=run([compiler,*argv],d,status=1,options=empty)
    f,l,c,reason=diag
    assert not r.stdout and r.stderr==f'{f}:{l}:{c}: error: {reason}\n'.encode(),(d,r.stderr,diag)
    if hold is None:assert not list(d.glob('unit.[od]'))
    else:assert (d/'unit.o').read_bytes()==hold and (d/'unit.d').read_bytes()==held_dep
    assert not list(d.glob('.cozaic-*.tmp'))
    return r.stderr

narrow='narrow integer types are supported only in scalar typedef declarations'
hold=positive('blank-control',control,count=1044,keep=True)
assert sha(hold)=='cfa24748eee663bcfc56d68563188e5c2d2de0496bca466ea145c91f9327afdf'
for name,files,file,line in (
    ('extract',stock,'unit.c',13),('extract-crlf',qstock,'subject.h',13),
    ('whole',whole,'word.h',35),('whole-crlf',qwhole,'word.h',35),
):
    diag=(file,line,9,narrow)
    with tempfile.TemporaryDirectory(prefix='cozaic-slen-old-') as temp:
        first=reject(Path(temp),old,files,diag)
    d=out/name/'pre-admission'
    assert first==reject(d,old,files,diag,hold=hold)
    write(d,{'old.err':first,'unit.i':pp(old,d)})
extract_o=positive('extract',stock,refs=(0,2),count=212,loc=('unit.c',13))
assert positive('extract-crlf',qstock,loc=('subject.h',13))==extract_o
whole_o=positive('whole',whole,refs=(0,2),count=1170,loc=('word.h',35))
assert positive('whole-crlf',qwhole,loc=('word.h',35))==whole_o
edit_o=positive('edited',edited,refs=(0,2),count=1170,loc=('word.h',35))
assert edit_o!=whole_o
bridge_o=positive('bridge',bridge,refs=(0,2))

# Prove all unchanged stock bodies against their previous standalone
# code, normalizing only rel32 call placements resolved by symbol.
def decoded(path):
    obj,sections,syms,rel=read_et_rel(path)
    sec=next(s for s in sections if s['name']=='.text')
    text=section_bytes(obj,sec)
    ins=decode_text(path,text)
    f={s['name']:s for s in syms if s['type']==2 and s['section']==sec['index']}
    code={name:[(at,text[at:at+n],op) for at,(n,op) in sorted(ins.items()) if includes(s,at,n)]
          for name,s in f.items()}
    return text,sections,f,rel,code

def target(at,raw):
    return at+len(raw)+int.from_bytes(raw[-4:],'little',signed=True)
def canonical(f,rows):
    names={s['value']:name for name,s in f.items()}
    return [names[target(at,b)] if b[0]==0xe8 and len(b)==5 else b for at,b,_ in rows]

text,sections,f,rel,code=decoded(out/'whole/unit.o')
_,_,bf,brel,bcode=decoded(out/'blank-control/unit.o')
assert not rel and not brel and len(f)==30 and len(bf)==28
assert [k for k,s in f.items() if s['bind']==0]==[
    'ld64','ld32','ld16','st64','st32','st16','zeros','slen','same','eq','lower8','lower','eqi','last_slash','line_in']
assert next(s['info'] for s in sections if s['name']=='.symtab')==17
assert all(canonical(f,code[k])==canonical(bf,bcode[k]) for k in bf)
assert [k for k,s in f.items() if s['bind']==1]==[k for k,s in bf.items() if s['bind']==1]+['slen_entry']
core=code['slen']
calls=[(at,target(at,b)) for at,b,_ in core if b[0]==0xe8 and len(b)==5]
assert [v for at,v in calls]==[f['ld64']['value'],f['zeros']['value']]*2
assert [v for v in canonical(f,code['slen_entry']) if isinstance(v,str)]==['slen']

def unique(rows,b):
    i,=[i for i,(_,raw,_) in enumerate(rows) if raw==b]
    return i

step=unique(core,b'\x48\x83\x45\xf0\x08')
bsf=unique(core,b'\x48\x0f\xbc\xc0')
test=unique(core,b'\x48\x85\xc0')
assert core[test+1][1][:2]==b'\x0f\x85'
assert core[test+1][0]==core[test][0]+3 and step==test+2
end=target(*core[test+1][:2])
assert calls[1][0]<core[step][0]<calls[2][0]<calls[3][0]<end<core[bsf][0]
back,=[(at,b) for at,b,op in core if b[0]==0xe9 and len(b)==5]
assert target(*back)==core[test-1][0]
assert [(at,op) for at,b,op in code['ld64'] if op=='mov rax,QWORD PTR [rax]']
assert core[bsf-4][1:2]==(b'\x48\x29\x04\x24',)
_,_,_,_,bc=decoded(out/'bridge/unit.o')
far=unique(bc['local_far'],b'\x48\x83\x85\x78\xff\xff\xff\x08')
unique(bc['signed_negative'],b'\x0f\x9c\xc0')
unique(bc['unsigned_shift'],b'\x48\xd1\xe8')
unique(bc['bit64'],b'\x48\x0f\xbc\xc0')

# Test pinned typed drivers, both normal and changed oracle on defined
# inputs. Browser reuses these same independently linked x86 drivers.
write(out,{'driver.c':(here/'slen-driver.c').read_bytes()})
expected={'driver.o':b'5040 aligned in-allocation slen cases\n',
          'bridge-driver.o':b'192 address views, 1824 signed differences, 480 sequenced home events, 192 scope cases, 128 nonzero ctz64 plus a skipped zero\n'}
def linked(name,driver,obj,args=(),status=0):
    d=out/name
    exe=d/('app-'+obj+'-'+str(len(links)))
    run([linker,out/driver,d/obj,'-o',exe],d)
    r=run([exe,*args],d,status=status)
    assert not r.stderr and r.stdout==(b'' if status else expected[driver])

run([*ref,'-O2','-c','driver.c'])
run([*ref,'-O2','-DCURSOR_BRIDGE','-c','driver.c','-o','bridge-driver.o'])
for name in ('extract','whole','whole-crlf','edited','bridge'):
    d='bridge-driver.o' if name=='bridge' else 'driver.o'
    args=['edited'] if name=='edited' else []
    for obj in ('unit.o','gcc0.o','gcc2.o') if name!='whole-crlf' else ('unit.o',):
        linked(name,d,obj,args)
    links.append(dict(name=name,driver=d,args=args,status=0))
linked('edited','driver.o','unit.o',status=1)
links.append(dict(name='edited',driver='driver.o',args=[],status=1))
write(out,{'length.stdout':expected['driver.o'],'bridge.stdout':expected['bridge-driver.o']})

heading='typedef unsigned char u8;\nunsigned long take(const u8 *);\n'
self_read='byte cursor cannot read its own initializer'
pointer_init='byte cursor requires a matching pointer initializer'
assignment='assignment needs a writable lvalue'
int_value='expected an integer value'
end_stmt='expected ; after expression'
then_scalar='expected an automatic scalar assignment after byte cursor step'
const_old='const-qualified automatic/parameter types outside subset'
cast_new='const unsigned char * cast requires a byte address or const char * parameter'
no_shadow='a typedef name cannot be shadowed in this subset'
unknown='unknown function'
def limited(name,body,before,after=None,*,quoted=False):
    text=heading+body+'\n'
    files=({'unit.c':b'#include "boundary.h"\r\n','boundary.h':crlf(text.encode())}
           if quoted else {'unit.c':text.encode()})
    file='boundary.h' if quoted else 'unit.c'
    d=out/name
    first=(file,3,*before)
    current=(file,3,*(after or before))
    write(d,{'old.err':reject(d,old,files,first,hold=hold),
             'new.err':reject(d,cli,files,current,hold=hold)})
    dense=pp(cli,d)
    assert dense==pp(old,d),name
    write(d,{'unit.i':dense})
    manifest.append(dict(name=name,inputs=list(files),phase='object',
                         error=dict(file=file,line=3,column=current[2],reason=current[3])))
    if not quoted:
        return dict(offset=sum(map(len,dense.splitlines(keepends=True)[:2]))+current[2]-1,reason=current[3])
    return None

boundaries=(
 ('pending-direct','unsigned long f(const u8 *s){const u8 *p=p;return take(s);}',(36,narrow),(42,self_read)),
 ('pending-call','unsigned long f(const u8 *s){const u8 *p=(const u8 *)take(p);return take(s);}',(36,narrow),(59,self_read)),
 ('pending-shadow','unsigned long f(const u8 *p){{const u8 *p=p;return take(p);}return take(p);}',(37,narrow),(43,self_read)),
 ('wrong-init','unsigned long f(const char *s){const u8 *p=s;return take(p);}',(38,narrow),(45,pointer_init)),
 ('missing-init','unsigned long f(void){const u8 *p;return 0;}',(29,narrow),None),
 ('multi-init','unsigned long f(const u8 *s){const u8 *p=s,*q=s;return take(p);}',(36,narrow),(43,'expected ; after byte cursor declaration')),
 ('qualifier-object','unsigned long f(const u8 *s){const u8 *const p=s;return take(p);}',(36,narrow),None),
 ('double-star','unsigned long f(const u8 *s){const u8 **p=s;return take(p);}',(36,narrow),None),
 ('local-index','int f(const u8 *s){const u8 *p=s;return p[0u];}',(26,narrow),(42,int_value)),
 ('local-deref','int f(const u8 *s){const u8 *p=s;return *p;}',(26,narrow),(41,'unsupported or missing expression')),
 ('local-copy','unsigned long f(const u8 *s){const u8 *p=s;unsigned long v;__builtin_memcpy(&v,p,8);return v;}',(36,narrow),(80,'fixed byte copy requires a const unsigned char * parameter')),
 ('local-offset','unsigned long f(const u8 *s){const u8 *p=s;return take(p+1u);}',(36,narrow),(60,int_value)),
 ('local-truth','int f(const u8 *s){const u8 *p=s;return !p;}',(26,narrow),(43,int_value)),
 ('local-step-value','unsigned long f(const u8 *s){const u8 *p=s;return take(p+=8);}',(36,narrow),(60,assignment)),
 ('local-step-for','int f(const u8 *s,int z){const u8 *p=s;for(;z;p+=8)--z;return z;}',(32,narrow),(51,assignment)),
 ('local-grouped-step','int f(const u8 *s){const u8 *p=s;(p+=8);return 0;}',(26,narrow),(39,assignment)),
 ('computed-step','int f(const u8 *s){const u8 *p=s;p+=4+4;return 0;}',(26,narrow),(40,assignment)),
 ('long-step','int f(const u8 *s){const u8 *p=s;p+=8L;return 0;}',(26,narrow),(39,assignment)),
 ('range-step','int f(const u8 *s){const u8 *p=s;p+=128;return 0;}',(26,narrow),(40,assignment)),
 ('local-tail-parameter','int f(const u8 *s,int z){const u8 *p=s;p+=8,z=1;return z;}',(32,narrow),(45,then_scalar)),
 ('local-tail-const','int f(const u8 *s){const u8 *p=s;const int z=0;p+=8,z=1;return z;}',(26,narrow),(56,assignment)),
 ('local-tail-wide','int f(const u8 *s){const u8 *p=s;p+=8,0x123456789abcdef0ull;return 0;}',(26,narrow),(39,then_scalar)),
 ('local-tail-comma','int f(const u8 *s){const u8 *p=s;int z=0;p+=8,z=1,z=2;return z;}',(26,narrow),(50,end_stmt)),
 ('local-tail-missing','int f(const u8 *s){const u8 *p=s;int z=0;p+=8,z=1}',(26,narrow),(50,end_stmt)),
 ('local-after-poststep','int f(const u8 *s,const char *t){const u8 *p=s;t++,p+=8;return 0;}',(40,narrow),(52,'expected discarded const char * postincrement')),
 ('local-before-poststep','int f(const u8 *s,const char *t){const u8 *p=s;p+=8,t++;return 0;}',(40,narrow),(54,'increment needs a writable scalar lvalue')),
 ('copy-after-local','unsigned long f(const u8 *s){const u8 *p=s;unsigned long v;p+=8,__builtin_memcpy(&v,s,8);return v;}',(36,narrow),(65,then_scalar)),
 ('copy-before-local','unsigned long f(const u8 *s){const u8 *p=s;unsigned long v;__builtin_memcpy(&v,s,8),p+=8;return v;}',(36,narrow),(84,end_stmt)),
 ('formal-only-minus','long f(const u8 *a,const u8*b){return a-b;}',(42,int_value),None),
 ('different-ptr-minus','long f(const u8 *s,const char *t){const u8 *p=s;return p-t;}',(41,narrow),(59,int_value)),
 ('local-pointer-eq','int f(const u8 *s){const u8 *p=s;return p==s;}',(26,narrow),(45,int_value)),
 ('local-before-formal','unsigned long f(const u8 *s){const u8 *p=s;return late(p);}\nunsigned long late(const u8 *s){return take(s);}',(36,narrow),(51,'pointer forwarding requires a visible function declaration')),
 ('local-to-int','unsigned long f(const u8 *s){const u8 *p=s;return (unsigned long)p;}',(36,narrow),(51,'64-bit integer casts are outside scalar transport')),
 ('null-implicit','unsigned long f(void){const u8 *p=0;return take(p);}',(29,narrow),(36,pointer_init)),
 ('constant-cast','unsigned long f(void){return take((const u8 *)0UL);}',(36,const_old),(35,cast_new)),
 ('constant-wide','unsigned long f(void){return take((const u8 *)0x100000000UL);}',(36,const_old),(35,cast_new)),
 ('wrong-int-cast','unsigned long f(unsigned u){return take((const u8 *)u);}',(42,const_old),(41,cast_new)),
 ('wrong-rank-cast','unsigned long f(unsigned long long u){return take((const u8 *)u);}',(52,const_old),(51,cast_new)),
 ('param-alias-shadow','unsigned long f(int u8,const char *p){return take((const u8 *)p);}',(21,no_shadow),None),
 ('local-alias-shadow','unsigned long f(const char *s){int u8=1;const u8 *z=(const unsigned char *)s;return take(z)+u8;}',(36,no_shadow),None),
 ('ctz64-missing','int f(void){return __builtin_ctzll();}',(20,unknown),(20,'__builtin_ctzll requires exactly one argument')),
 ('ctz64-pointer','int f(const u8 *s){return __builtin_ctzll(s);}',(27,unknown),(27,'__builtin_ctzll requires an integer argument')),
 ('ctz64-typo','int f(void){return __builtin_ctzlt(4ULL);}',(20,unknown),None),
 ('ctz64-hidden','int f(int __builtin_ctzll){return __builtin_ctzll(4ULL);}',(35,'a local scalar cannot be called'),None),
 ('ctz64-next-error','int f(void){return __builtin_ctzll(unknown,4ULL);}',(20,unknown),(36,'unknown variable')),
)
raw_rejection=None
for name,body,before,after in boundaries:
    check=limited(name,body,before,after,quoted=name in ('pending-call','copy-after-local','constant-wide'))
    if name=='local-tail-wide':raw_rejection=check
assert raw_rejection and (out/'local-tail-wide/unit.i').read_bytes()[raw_rejection['offset']:].startswith(b'0x12345678')
write(out,{'raw-rejection.json':(json.dumps(raw_rejection)+'\n').encode()})

# A syntactic constant-leaf fence, not an ICE evaluator or address test.
# This deliberately compile-only expression is never linked or executed.
positive('composed-zero',{'unit.c':(heading+
    'unsigned long f(void){return take((const u8 *)(0UL+0UL));}\n').encode()})
positive('future-ordinary',{'unit.c':b'int probe(int u8){return u8;} typedef unsigned char u8;\n'},keep=True)
def capacity(n):
    cursor=lambda i:'s' if i<0 else f'p{i}'
    copies=''.join(f'const u8 *p{i}={cursor(i-1)};' for i in range(n))
    return 'unsigned long f(const u8*s){'+copies+f'return take({cursor(n-1)});}}'
fit=('unsigned long cap(const u8 *s){unsigned int a[2048],b[2048],c[2048],d[2044];'
     'const u8 *p=s;return take(p);}')
over=fit.replace('d[2044]','d[2046]')
positive('slots-fit',{'unit.c':(heading+capacity(95)+'\n').encode()})
overflow=capacity(512)
limited('slots-over',overflow,(overflow.index('const u8 *p0')+7,narrow),
        (overflow.index('p511=')+1,'too many live variables'))
positive('frame-fit',{'unit.c':(heading+fit+'\n').encode()})
limited('frame-over',over,(over.index('const u8 *p')+7,narrow),
        (over.index('*p=')+2,'automatic array frame exceeds capacity'))

# Real Make: only consumers of the pristine header are stale. A single
# defined shift edit changes the independent listed result; restore.
m=out/'make'
write(m,{**whole,'peer.c':b'int untouched(int n){return n+1;}\n',
         'Makefile':b'''all: verify
verify: unit.o peer.o driver.o
\t$(LD) $^ -o $@
%.o: %.c
\t$(CC) -MMD -c $<
-include unit.d peer.d
''',
         'driver.o':(out/'driver.o').read_bytes()})
cmd=[make,'--no-print-directory',f'CC={cli}',f'LD={linker}']
full=run(cmd,m).stdout
assert b'-c unit.c' in full and b'-c peer.c' in full
assert (m/'unit.o').read_bytes()==whole_o
assert (m/'unit.d').read_bytes()==b'unit.o: unit.c word.h\n'
assert (m/'peer.d').read_bytes()==b'peer.o: peer.c\n'
assert run([m/'verify'],m).stdout==expected['driver.o']
assert b'Nothing to be done' in run(cmd,m).stdout
peer=(m/'peer.o').stat().st_mtime_ns
write(m,{'word.h':edited_raw})
changed=run(cmd,m).stdout
assert b'-c unit.c' in changed and b'-c peer.c' not in changed and b'-o verify' in changed
assert (m/'peer.o').stat().st_mtime_ns==peer and (m/'unit.o').read_bytes()==edit_o
assert run([m/'verify','edited'],m).stdout==expected['driver.o']
assert run([m/'verify'],m,status=1).stdout==b''
write(m,{'word.h':raw})
restore=run(cmd,m).stdout
assert b'-c unit.c' in restore and b'-c peer.c' not in restore and b'-o verify' in restore
assert (m/'unit.o').read_bytes()==whole_o and (m/'peer.o').stat().st_mtime_ns==peer
assert run([m/'verify'],m).stdout==expected['driver.o']
assert b'Nothing to be done' in run(cmd,m).stdout
write(m,{'commands.out':full+changed+restore})

report=dict(headerSHA=sha(raw),originalBytes=3908,extractSHA=sha(extract),wholePP=1170,extractPP=212,
            wholeObject=sha(whole_o),extractObject=sha(extract_o),bridgeObject=sha(bridge_o),
            textBytes=len(text),localFunctions=15,publicBridges=15,relocations=0,priorBodies=28,
            alignedLengths=5040,pointerViews=192,differences=1824,sequenced=480,scopes=192,ctz64=128,
            strideAt=core[step][0],farStrideAt=bc['local_far'][far][0],bsfAt=core[bsf][0],
            resetAt=core[test-1][0],slots=96,frame=32768,selectiveMake=True,
            fixtures=len(manifest),workerLinks=len(links),rejections=len(boundaries)+2)
for name,obj in [('manifest',manifest),('links',links),('native',report)]:
    write(out,{name+'.json':(json.dumps(obj,indent=2)+'\n').encode()})
print(json.dumps(report))
