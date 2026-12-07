#!/usr/bin/env python3
"""Untouched diagnostic forwarding, nominal types and the existing x86-64 carrier."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text

p=argparse.ArgumentParser(description=__doc__)
for name in ('compiler','baseline','local-baseline','uchar-baseline','mutable-baseline',
             'plain-baseline','reference-root','results'):
    p.add_argument('--'+name,required=True,type=Path)
a=p.parse_args()
cli,old,public_old,local_old,mutable_old,plain_old,root,out=(getattr(a,k).resolve() for k in
    ('compiler','baseline','local_baseline','uchar_baseline','mutable_baseline','plain_baseline','reference_root','results'))
out.mkdir(parents=True,exist_ok=True)
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for k in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
          'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(k,None)
strict={**env,'PATH':''}


def run(argv,cwd=out,*,settings=env,status=0):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=30)
    assert r.returncode==status,(argv,r.returncode,r.stdout,r.stderr)
    return r


def write(d,files):
    d.mkdir(exist_ok=True,parents=True)
    for k,v in files.items():(d/k).write_bytes(v)


def sha(b):return hashlib.sha256(b).hexdigest()


gcc,make=(root/'usr/bin'/k for k in ('gcc','make'))
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors']
ld=env.get('CC_LINKER','cc')
legacy='const-qualified automatic/parameter types outside subset'
integer='expected an integer value'
discard='const char * values may only be forwarded as call arguments'
wrong='expected matching const char * argument'
writable='assignment needs a writable lvalue'
rows,links=[],[]
opts=['-MMD','-c','unit.c']
read=lambda d,k:(d/k).read_bytes()
erase=lambda src:re.sub(rb'\bconst\s+char\s*\*',b'unsigned long ',src)
char_shape=lambda src:re.sub(rb'\bconst\s+(?:unsigned\s+char|u8|leaf)\s*\*',b'const char *',src)
full_output=b'64 RDX pointers, 256 register/stack swaps, 256 scalar effects, high distinct same-content buffers and null OK\n'
actual={}


def admit(name,files,*,modes=(0,),locate=None,reference_flags=(),shape=erase,shape_compiler=old):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,settings=strict).stdout
    assert pp==run([old,'-E','-P','unit.c'],d,settings=strict).stdout
    (d/'unit.i').write_bytes(pp)
    run([cli,*opts],d,settings=strict)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert read(d,'unit.d')==dep
    for mode in modes:
        run([*ref,f'-O{mode}','-Wall','-Wextra','-Werror',*reference_flags,*opts,
             '-MT','unit.o','-MF','ref.d','-o',f'gcc{mode}.o'],d)
        assert read(d,'ref.d')==dep
    # Permute only the ABI carrier's source spelling in this old shape
    # reference. Never link it to an incompatible prototype.
    if shape is not None:
        carrier=d/'unlinked-carrier'
        write(carrier,{k:shape(v) for k,v in files.items()})
        run([shape_compiler,*opts],carrier,settings=strict)
        assert read(d,'unit.o')==read(carrier,'unit.o') and read(carrier,'unit.d')==dep
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if locate:
        token,file,line,column=locate
        row.update(locate=[pp.index(token)],locations=[dict(file=file,line=line,column=column)])
    rows.append(row)
    actual[name]=read(d,'unit.o')
    return d


def instructions(d,observed,relocation_names):
    elf=d/'unit.o'
    raw,secs,syms,rels=read_et_rel(elf)
    code=section_bytes(raw,next(s for s in secs if s['name']=='.text'))
    ops=decode_text(elf,code)
    for at,encoded in observed.items():
        check=bytes.fromhex(encoded)
        assert len(check)==ops[at][0] and code[at:at+len(check)]==check,(d,at)
    assert [(syms[info>>32]['name'],info&0xffffffff,add) for _,info,add in rels]==[
        (key,4,-4) for key in relocation_names]
    assert all(code[off-1]==0xe8 for off,_,_ in rels)
    return code,secs,syms,rels,ops


src=here.parent.parent/'src'
typedef=b'typedef unsigned U32;\n'
body=b'void pp_macro_error(U32 file,U32 off,const char *reason){error(file,off,reason);}\n'
bridge=b'void error(U32 file, U32 off, const char *msg)'
pp=(src/'preprocess.c').read_bytes()
assert (src/'lex/token.h').read_bytes().count(typedef)==1
assert pp.count(b'static '+bridge.replace(b', ',b',')+b'{')==pp.count(body)==1
source=typedef+bridge+b';\n'+body
assert len(source)==152 and sha(source)=='0362cc087b6abc748b74b09487da6311af2e7f66688738ba2b15b77c2745e2a1'
history=out/'predecessor'
write(history,{'unit.c':source})
before=run([old,*opts],history,settings=strict,status=1)
assert not before.stdout and before.stderr==f'unit.c:2:31: error: {legacy}\n'.encode()
assert not list(history.glob('unit.[od]'))
(history/'old.err').write_bytes(before.stderr)

stock=admit('original',{'unit.c':source},modes=(0,2),locate=(b'const char *msg','unit.c',2,31))
assert len(actual['original'])==936 and sha(actual['original'])=='e4f4bbabde1c7ad0231adf00214ca4daaedc9078fefd325908fdfbf6aa34ac8c'
assert read(stock,'unit.i')==source
instructions(stock,{0x17:'48 89 95 f0 ff ff ff',0x37:'48 8b 85 f0 ff ff ff',
                    0x3e:'48 89 44 24 10',0x45:'5a',0x46:'e8 00 00 00 00'},['error'])

stack=b'''void pointer_sink(const char *,unsigned,unsigned long,int,unsigned,unsigned,const char *,unsigned long);
unsigned next_scalar(unsigned);
void pointer_stack(const char *a,unsigned a1,unsigned long a2,int a3,unsigned a4,unsigned a5,const char *b,unsigned long a7){
  pointer_sink((b),next_scalar(a5),a2,a3,a4,a1,((a)),a7);
}
'''
swapped=stack.replace(b'pointer_sink((b),',b'pointer_sink((a),').replace(b',((a)),',b',((b)),')
assert swapped!=stack and len(swapped)==len(stack)
moved=admit('stack',{'unit.c':stack},modes=(0,2))
badmove=admit('swap-control',{'unit.c':swapped})
assert len(actual['stack'])==1136 and sha(actual['stack'])=='7ee1abb824114571db22deb8ad423da0a1f4255c2893fb0758da4ea80ac0aca2'
assert actual['swap-control']!=actual['stack']
instructions(moved,{0xb:'48 89 bd f8 ff ff ff',0x33:'48 8b 85 10 00 00 00',
                    0x53:'48 8b 85 d0 ff ff ff',0x6d:'e8 00 00 00 00',
                    0xa4:'48 8b 85 f8 ff ff ff',0xab:'48 89 44 24 30',
                    0xbc:'5f',0xc4:'e8 00 00 00 00'},['next_scalar','pointer_sink'])

quoted=b'#include "subject.h"\r\n'
salted=source.replace(b'error(file,off,reason);',b'error(file,off+SALT,reason);')
assert salted!=source
header=lambda salt:f'#define SALT {salt}u\r\n'.encode()+salted.replace(b'\n',b'\r\n')
admit('header',{'unit.c':quoted,'subject.h':header(0)},locate=(b'const char *msg','subject.h',3,31))
admit('edited',{'unit.c':quoted,'subject.h':header(1)},locate=(b'const char *msg','subject.h',3,31))
assert actual['header']!=actual['edited']
admit('old-lane',{'unit.c':erase(source)})
assert actual['old-lane']==actual['original']

# Existing hot ABI shape, including R9, stack slots 7/8 and slot 16.
names=[f'p{i}' for i in range(16)]
params=', '.join('const char *'+n for n in names)
types=','.join(['const char *']*16)
arguments=','.join(reversed(names))
edges=f'''extern void limit_sink({types});
void forward_limit({params}){{limit_sink({arguments});}}
int pointer_mark(const char *);
int wide_marker(unsigned long);
extern int pointer_next(const char *);
int pointer_entry(int depth,const char *reason){{
  {{unsigned long reason=0x100000001UL;wide_marker(reason);}}
  if(depth)return pointer_entry(depth-1,(reason))+1;
  return pointer_next(reason);
}}
int pointer_next(const char *reason){{return pointer_mark((reason));}}
'''.encode()
admit('cap-visible-shadow',{'unit.c':edges},modes=(0,2))
edge=r'''
static char slots[16];
static unsigned errors,steps,calls,marks;
int pointer_mark(const char *p){++marks;if(p!=slots+13)++errors;return 9;}
int wide_marker(unsigned long p){++steps;if(p!=0x100000001UL)++errors;return 0;}
'''+f'''
void forward_limit({types});
int pointer_entry(int,const char *);
void limit_sink({params}){{
  const char *p[]={{{','.join(names)}}};
  ++calls;
  for(unsigned i=0;i<16;++i){{if(p[i]!=slots+15-i)++errors;}}
}}
int main(void){{
  forward_limit({','.join(f'slots+{i}' for i in range(16))});
  return pointer_entry(3,slots+13)!=12||errors||steps!=4u||calls!=1u||marks!=1u;
}}
'''
(out/'edge.c').write_text(edge)
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',out/'edge.c'])
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',here/'pointer-driver.c','-o','driver.o'])
(out/'expected.stdout').write_bytes(full_output)
(out/'empty.stdout').write_bytes(b'')


def link(name,cases,references=(),*,driver='driver',args=(),status=0,stdout='expected.stdout',worker=True):
    exe=out/('app-'+name)
    run([ld,out/(driver+'.o'),*[out/c/'unit.o' for c in cases],
         *[out/o for o in references],'-o',exe])
    r=run([exe,*args],status=status)
    assert r.stdout==read(out,stdout) and not r.stderr,(name,r.stdout,r.stderr)
    if worker:
        links.append(dict(name=name,cases=cases,references=references,driver=driver,
                          args=args,status=status,stdout=stdout))


# Pinned independent caller/callee driver plus all Cozaic/GCC O0/O2
# transit-TU combinations. Only objects with the actual pointer signature.
for i,j in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    picks=[('original',i),('stack',j)]
    cases=[name for name,o in picks if o=='unit.o']
    refs=[name+'/'+o for name,o in picks if o!='unit.o']
    link(i[:-2]+'-'+j[:-2],cases,refs,worker=bool(cases))
link('bad-permutation',['original','swap-control'],status=5,stdout='empty.stdout')
link('gcc-bad-permutation',[],['original/gcc0.o','swap-control/gcc0.o'],status=5,
     stdout='empty.stdout',worker=False)
link('header',['header','stack'])
link('edited',['edited','stack'],args=['edited'])
link('edge',['cap-visible-shadow'],driver='edge',stdout='empty.stdout')
for mode in (0,2):
    link('gcc-edge-'+str(mode),[],[f'cap-visible-shadow/gcc{mode}.o'],
         driver='edge',stdout='empty.stdout',worker=False)

def make_rebuild(header,stack,driver,expected,first,edited,peer=None):
    with tempfile.TemporaryDirectory(prefix='cozaic-pointer-make-') as temp:
        d=Path(temp)
        files={'unit.c':quoted,'subject.h':header(0),'stack.c':stack,
               'driver.o':read(out,driver+'.o')}
        deps='unit.o stack.o driver.o'
        if peer:
            files['peer.o']=read(out,peer)
            deps+=' peer.o'
        write(d,files)
        (d/'Makefile').write_text(f'''app: {deps}
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d stack.d
''')
        for f in d.iterdir():os.utime(f,(1700000000,1700000000))
        cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),'LINKER='+ld]
        run(cmd,d);assert run(['./app'],d).stdout==expected;run([*cmd,'-q'],d)
        assert read(d,'unit.o')==first
        for i,salt in ((1,1),(3,0)):
            t=1700000000+i
            products=('app',*deps.split())
            for f in products:os.utime(d/f,(t,t))
            (d/'subject.h').write_bytes(header(salt));os.utime(d/'subject.h',(t+1,t+1))
            run([*cmd,'-q'],d,status=1);run(cmd,d)
            assert run(['./app',*(['edited'] if salt else [])],d).stdout==expected
            run([*cmd,'-q'],d)
            assert {f for f in products if (d/f).stat().st_mtime_ns!=t*10**9}=={'unit.o','app'}
            assert read(d,'unit.o')==(edited if salt else first)
            assert read(d,'unit.d')==b'unit.o: unit.c subject.h\n'


make_rebuild(header,stack,'driver',full_output,actual['header'],actual['edited'])

def body_of(s):return 'void f(const char *p){'+s+'}'


unchanged=[
 ('const-int','void f(@const int p);',legacy),
 ('no-star','void f(@const char p);',legacy),
 ('wrong-pointee','void f(@const signed char *p);',legacy),
 ('const-void','void f(@const void *p);',legacy),
 ('no-const','void f(@char *p);','plain char is outside the admitted scalar types'),
 ('unsigned-char','void f(@unsigned char *p);','narrow integer types are supported only in scalar typedef declarations'),
 ('extra-star','void f(@const char **p);',legacy),
 ('const-pointer','void f(@const char *const p);',legacy),
 ('parameter-array','void f(@const char *p[2]);',legacy),
 ('function-pointer','void f(@const char (*p)(void));',legacy),
 ('pointer-typedef','typedef @const char *P;',legacy),
 ('pointer-return','const @char *f(void);','plain char is outside the admitted scalar types'),
 ('pointer-global','extern const @char *p;','plain char is outside the admitted scalar types'),
 ('pointer-member','struct P{@const char *p;int q;};',legacy),
 ('pointer-local','void f(void){const @char *p;}','plain char is outside the admitted scalar types'),
 ('pointer-cast-target','unsigned long f(unsigned long x){return (@const char *)x;}',legacy),
 ('lex-first','void f(const char *p){@_Atomic int x;}','C keyword outside the implemented grammar'),
 ('pp-first','void f(const char *p){}\n#@error sentinel','unsupported preprocessing directive'),
]
unchanged += [(f'sentinel-{i}','void f(@'+s,legacy)
              for i,s in enumerate(('const','const char','const char *','const char *p'))]
new=[
 ('main','int main(@const char *p){return 0;}','const char * parameters are outside the main entry-point subset'),
 ('prototype-pointer-last','void f(unsigned long);void @f(const char *);','conflicting parameter type'),
 ('prototype-integer-last','void f(const char *);void @f(unsigned long);','conflicting parameter type'),
 ('missing-name','void f(const char *)@{}','parameter of a definition needs a name'),
 ('duplicated','void f(const char *p,const char *@p){}','duplicate variable'),
 ('typedef-name','typedef int T;void f(const char *@T){}','a typedef name cannot be shadowed in this subset'),
 ('variadic','void f(const char *p,@...);','expected int, unsigned int, or declared type name'),
 ('late','void f(const char *p){@later(p);} void later(const char *p){}',
  'pointer forwarding requires a visible function declaration'),
 ('integer-argument','void g(const char *);void f(unsigned long p){g(p@);}',wrong),
 ('integer-shadow','void g(const char *);'+body_of('{unsigned long p=1UL;g(p@);}'),wrong),
 ('literal-null','void g(const char *);'+body_of('g(0@);'),wrong),
 ('long-null','void g(const char *);'+body_of('g(0UL@);'),wrong),
 ('not-int-sink','void g(unsigned long);'+body_of('g(p@);'),integer),
 ('not-pair-sink','struct P{int a,b;};void g(struct P);'+body_of('g(p@);'),'expected matching pair type'),
 ('not-pair-argument','struct P{int a,b;};void g(const char *);void f(struct P p){g(p@);}',wrong),
 ('not-callable',body_of('@p(1);'),'a local scalar cannot be called'),
 ('assign-integer',body_of('p=1@;'),writable),
 ('assign-other','void f(const char *p,const char *q){p=q@;}',writable),
 ('compound',body_of('p+=1@;'),writable),
 ('postfix',body_of('p@++;'),'increment needs a writable scalar lvalue'),
 ('prefix',body_of('++p@;'),integer),
 ('void-return',body_of('return @p;'),'expected ; after return'),
 ('nonvoid-return','int f(const char *p){return p@;}',integer),
 ('integer-initializer',body_of('long x=p@;'),integer),
 ('unary',body_of('!p@;'),integer),
 ('binary',body_of('p==p@;'),integer),
 ('truth',body_of('if(p@)return;'),integer),
 ('choice',body_of('1?p:p@;'),integer),
 ('logic',body_of('1||p@;'),integer),
 ('index',body_of('int a[3];a[p@];'),integer),
 ('scalar-cast',body_of('@(int)p;'),'scalar cast requires an int or unsigned operand'),
 ('wide-cast',body_of('@(long)p;'),'64-bit integer casts are outside scalar transport'),
 ('take-address',body_of('@&p;'),'unsupported or missing expression'),
 ('deref',body_of('@*p;'),'unsupported or missing expression'),
 ('subscript',body_of('p@[0];'),discard),
 ('member',body_of('p.@value;'),'member access requires a pair'),
 ('builtin',body_of('@__builtin_ctz(p);'),'__builtin_ctz requires an integer argument'),
 ('discard',body_of('(p)@;'),discard),
 ('discard-init',body_of('for(p@;;)break;'),discard),
 ('discard-update',body_of('for(;;p@)break;'),discard),
 ('parameter-cap','void f('+','.join(f'const char *p{i}' for i in range(127))+',@const char *last);','too many parameters'),
 ('argument-cap','void g(const char *,...);'+body_of('@g('+','.join(['p']*128)+');'),'too many call arguments'),
]
def rejected(name,marked,reason,*,compiler=cli,exact_old=None,ref_reject=False):
    assert marked.count('@')==1
    at=marked.index('@'); line=2+marked[:at].count('\n');col=at-marked.rfind('\n',0,at)
    files={'unit.c':b'#include "bad.h"\r\n',
           'bad.h':('// physical prefix\n'+marked.replace('@','')+'\n').replace('\n','\r\n').encode()}
    d=out/name
    held=b'unit.o: unit.c held.h\n'
    write(d,{**files,'unit.o':actual['original'],'unit.d':held})
    expected=f'bad.h:{line}:{col}: error: {reason}\n'.encode()
    reject=run([compiler,*opts],d,settings=strict,status=1)
    assert not reject.stdout and reject.stderr==expected,(name,reject.stderr,expected)
    if exact_old:
        before=run([exact_old,*opts],d,settings=strict,status=1)
        assert not before.stdout and before.stderr==expected,(name,before.stderr,expected)
    if ref_reject:
        run([*ref,'-fsyntax-only','unit.c'],d,status=1)
    assert read(d,'unit.o')==actual['original'] and read(d,'unit.d')==held
    assert not list(d.glob('.cozaic-*.tmp'))
    return files,dict(name=name,inputs=list(files),phase='object',
                      error=dict(file='bad.h',line=line,column=col,reason=reason))

# The exact old CRLF pointer barriers now have two scoped outcomes.
# Keep their actual previous diagnostics and held products before
# using the same input in the current native/Worker corpus.
plain_sources={
    'postfix':'82def45c988e76669c6973a50df2e1748d4680a858103183e63531592b06e547',
    'deref':'20b5d40d4f09001d53a3e84b7c31ce37bd829fb88b76b6d54b229b5e176eb898',
}
for name,marked,reason in unchanged+new:
    if name in plain_sources:
        files,row=rejected(name,marked,reason,compiler=plain_old)
        d=out/name
        assert sha(files['bad.h'])==plain_sources[name]
        loc=row['error']
        historical=f"bad.h:{loc['line']}:{loc['column']}: error: {reason}\n".encode()
        write(d/'pre-plain-char',{**files,'unit.o':read(d,'unit.o'),'unit.d':read(d,'unit.d'),'old.err':historical})
        if name=='postfix':
            # This is a new effect, not the old unlinked integer-carrier
            # shape. Check its actual full-home INC below instead.
            admit(name,files,shape=None,reference_flags=('-Wno-unused-but-set-parameter',))
            instructions(d,{0x12:'48ff45f8'},[])
        else:
            moved,new_row=rejected(name,marked.replace('@*p;','*p@;'),
                                   'plain char read requires an integer value context')
            assert moved==files
            rows.append(new_row)
        continue
    crossing=name=='unsigned-char'
    files,row=rejected(name,marked,reason,compiler=mutable_old if crossing else cli,
                       exact_old=old if (name,marked,reason) in unchanged and not name.endswith('-cap') else None,
                       ref_reject=name.startswith('prototype-'))
    if crossing:
        # Same archived CRLF bytes, not removal of the historical check.
        loc=row['error']
        (out/name/'old.err').write_text(f"bad.h:{loc['line']}:{loc['column']}: error: {reason}\n")
        admit('migrated-unsigned-char',files,
              shape=lambda src:src.replace(b'unsigned char *',b'const unsigned char *'),
              shape_compiler=mutable_old)
    else:rows.append(row)

# Exact previous CRLF sources still reproduce their old failures with a
# retained .o/.d pair. Compile those very same bytes as new positive cases.
old_static='only file-scope static inline function definitions are supported'
for name,marked,reason,source_hash in (
    ('static','@static void f(const char *p){}',old_static,
     'caa026153b561341f9d4c1e8005b996ca5c58725afd99201de2442678d2d7b05'),
    ('static-inline','static inline void f(@const char *p){}',legacy,
     '7cf5a66168ce99d610f983052950b9df841c071d3e477658e5684e7d6c3afe1b'),
):
    files,row=rejected(name,marked,reason,compiler=public_old,exact_old=old)
    assert sha(files['bad.h'])==source_hash
    d=out/name
    assert sha(read(d,'unit.c'))=='768fb1b78b3345201fca7be13fbc7816a2cc1df2718955e12176461f3555634a'
    assert sha(read(d,'unit.d'))=='ef344d4e389229fe45266a9f15ad00939370e019ead4fb397976a8ac781e0033'
    loc=row['error']
    (d/'old.err').write_text(f"bad.h:{loc['line']}:{loc['column']}: error: {reason}\n")
    admit('migrated-'+name,files,reference_flags=('-Wno-unused-parameter','-Wno-unused-function'))
assert actual['migrated-static']==actual['migrated-static-inline']

start_rows,start_links=len(rows),len(links)
rg=(here.parents[2]/'you/src/rg/options.h').read_bytes()
word=(here.parents[2]/'toolchain/word.h').read_bytes()
local_type=b'typedef long i64;\n'
local_bridge=b'void warn_as(const char *path, i64 e, int named)'
local_body=b'static void warn(const char *path, i64 e) { warn_as(path, e, 0); }\n'
entry=b'void warn_entry(const char *path, i64 e)'
assert rg.count(b'static '+local_bridge+b' {')==rg.count(local_body)==word.count(local_type)==1
pre=local_type+local_bridge+b';\n'
body=entry+b' { warn(path, e); }\n'
original=pre+local_body+body
assert len(original)==195 and sha(original)=='1558d1391620179b4152a0081693aaa813c6f2a74554a9afba0a9b27b3170695'
past=out/'local-predecessor'
write(past,{'unit.c':original})
refusal=run([public_old,*opts],past,settings=strict,status=1)
assert not refusal.stdout and refusal.stderr==f'unit.c:3:1: error: {old_static}\n'.encode()
assert not list(past.glob('unit.[od]'))
(past/'old.err').write_bytes(refusal.stderr)
loc=admit('local-original',{'unit.c':original},modes=(0,2),locate=(b'static void warn','unit.c',3,1))
inline=original.replace(b'static void warn(',b'static inline void warn(')
admit('local-inline',{'unit.c':inline})
assert len(actual['local-original'])==1024
assert sha(actual['local-original'])=='f1f60383b6af81b54627cbd085954c8ee3cf959e77fcf0e7884fccc1139d761a'
assert actual['local-original']==actual['local-inline']
ofs=admit('local-order',{'unit.c':pre+entry+b';\n'+local_body+body})
assert sha(actual['local-order'])=='c92ecbe3c6e419352f5b6c7143f0ddec13c0f70c60d0593dd623cfb4499e6b1b'

def local_edge(d,caller,site,target,external,reloc,trace):
    code,secs,syms,rels,ops=instructions(d,trace,[external])
    text=next(s['index'] for s in secs if s['name']=='.text')
    assert next(s['info'] for s in secs if s['name']=='.symtab')==3
    bindings=[(s['name'],s['bind'],s['section']) for s in syms[2:]]
    assert bindings[0]==('warn',0,text) and len(bindings)==3
    assert set(bindings[1:])=={(external,1,0),(caller,1,text)}
    assert syms[2]['type']==2 and syms[2]['value']==target and rels[0][0]==reloc
    displacement=int.from_bytes(code[site+1:site+5],'little',signed=True)
    assert ops[site][0]==5 and code[site]==0xe8 and site+5+displacement==target
    return dict(site=site,target=target,displacement=displacement,externalRelocation=reloc)

local_calls=[local_edge(loc,'warn_entry',0x7e,0,'warn_as',0x42,{
    0x1d:'48 8b 85 f8 ff ff ff',0x65:'48 8b 85 f8 ff ff ff',
    0x7e:'e8 7d ff ff ff',
}),local_edge(ofs,'warn_entry',0x36,0x3d,'warn_as',0x7f,{0x36:'e8 02 00 00 00'})]
local_stack=b'''void warn_as_stack(int a,unsigned b,long c,int d,unsigned long e,int f,const char *path);
static inline void warn(int a,unsigned b,long c,int d,unsigned long e,int f,const char *path){
  warn_as_stack(a,b,c,d,e,f,((path)));
}
void warn_other(const char *path,long code){
  warn(113,0xfabc1234u,code,-57,0x9000000000000001UL,31,path);
}
'''
spilled=admit('local-stack',{'unit.c':local_stack},modes=(0,2))
assert sha(actual['local-stack'])=='09433e0a7a990ac995f92dea5f3bdc611780421eda0e132c53eb62ced6e9fb70'
local_calls.append(local_edge(spilled,'warn_other',0x11b,0,'warn_as_stack',0x9c,{
    0x32:'48 8b 85 10 00 00 00',0x87:'48 8b 85 d0 ff ff ff',
    0x107:'48 8b 85 f8 ff ff ff',0x10e:'48 89 44 24 30',0x11b:'e8 e0 fe ff ff',
}))
admit('local-recursive',{'unit.c':pre+b'''static void recur(const char *path,i64 e,int n){
  if(n)recur(path,e,n-1);else warn_as(path,e,0);
}
'''+entry+b' { recur(path, e, 2); }\n'})
admit('local-peer',{'unit.c':b'''extern void warn_as(const char *,long,int);
void warn(const char *path,long e){warn_as(path,e,1);}
'''})
local_salted=original.replace(b'warn_as(path, e, 0)',b'warn_as(path, e, NAMED)')
def local_header(edit):
    return f'#define NAMED {3 if edit else 0}\r\n'.encode()+local_salted.replace(b'\n',b'\r\n')
admit('local-header',{'unit.c':quoted,'subject.h':local_header(False)},
      locate=(b'static void warn','subject.h',4,1))
admit('local-edited',{'unit.c':quoted,'subject.h':local_header(True)},
      locate=(b'static void warn','subject.h',4,1))
assert actual['local-header']==actual['local-original']
edited_bytes=actual['local-edited']
changes=[(i,a,b) for i,(a,b) in enumerate(zip(actual['local-header'],edited_bytes)) if a!=b]
assert len(edited_bytes)==len(actual['local-header']) and changes==[(0x40+0x35,0,3)]
wrong_tag=original.replace(b'warn_as(path, e, 0)',b'warn_as(path, e, 1)')
assert wrong_tag!=original
admit('local-wrong-tag',{'unit.c':wrong_tag})
local_output=b'28 original forwards, 28 local slot-seven forwards, 28 public-name collisions; high32, identities, tags and once OK\n'
(out/'local.stdout').write_bytes(local_output)
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',here/'pointer-local-driver.c','-o','local-driver.o'])
peer='local-peer/gcc0.o'
for i,j in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    picks=[('local-original',i),('local-stack',j)]
    cases=[name for name,o in picks if o=='unit.o']
    refs=[name+'/'+o for name,o in picks if o!='unit.o']
    link('local-mix-'+i[:-2]+'-'+j[:-2],cases,[*refs,peer],worker=bool(cases),
         driver='local-driver',stdout='local.stdout')
for label in ('local-inline','local-order','local-recursive','local-header','local-edited','local-wrong-tag'):
    wrong_case=label=='local-wrong-tag'
    link(label,[label,'local-stack'],[peer],driver='local-driver',
         stdout='empty.stdout' if wrong_case else 'local.stdout',status=5 if wrong_case else 0,
         args=['edited'] if label=='local-edited' else [])
link('all-compiled-local-peer',['local-original','local-stack','local-peer'],driver='local-driver',stdout='local.stdout')
link('gcc-wrong-tag',[],['local-wrong-tag/gcc0.o','local-stack/gcc0.o',peer],
     driver='local-driver',stdout='empty.stdout',status=5,worker=False)
make_rebuild(local_header,local_stack,'local-driver',local_output,actual['local-header'],edited_bytes,peer)

local_refusals=[
 ('local-late','void go(const char *p){@f(p);} static void f(const char *p){}',
  'static inline function is not yet visible',False),
 ('local-wrong-type','static void f(const char *p){} void go(long p){f(p@);}',wrong,False),
 ('local-shadow','static void f(const char *p){} void go(const char *f){@f(f);}',
  'a local scalar cannot be called',False),
 ('local-duplicate-param','static void f(const char *p,const char *@p){}','duplicate variable',False),
 ('local-typedef-name','typedef long T;static inline void f(const char *@T){}',
  'a typedef name cannot be shadowed in this subset',False),
 ('local-unnamed','static inline void f(const char *)@{}','parameter of a definition needs a name',False),
 ('local-redeclaration','void f(const char *);static inline void @f(const char *p){}',
  'redeclaration of a static inline function is outside subset',False),
 ('local-first-decl','static inline void f(const char *p){} void @f(const char *);',
  'redeclaration of a static inline function is outside subset',False),
 ('local-repeat','static inline void f(const char *p){} static inline void @f(const char *p){}',
  'redeclaration of a static inline function is outside subset',False),
 ('local-inline-proto','static inline void f(const char *p)@;',
  'static inline requires a function definition',False),
 ('local-static-proto','@static void f(const char *p);',old_static,True),
 ('local-array','static inline void f(@const char *p[2]){}',legacy,True),
 ('local-dbl-pointer','static inline void f(@const char **p){}',legacy,True),
 ('local-main','static inline int @main(const char *p){return 0;}','static inline main is outside subset',True),
 ('local-old-pair','struct P{int x,y;};static inline void f(@struct P p){}',
  'static inline functions require scalar parameters',True),
 ('local-ptr-and-pair','struct P{int x,y;};static inline void f(const char *p,@struct P q){}',
  'static inline functions require scalar parameters',False),
 ('local-pair-return','struct P{int x,y;};static inline @struct P f(const char *p){}',
  'static inline functions require a scalar or void return',True),
 ('local-pointer-return','@static const char *f(void){}',old_static,True),
 ('local-not-writable','static void f(const char *p){p=1@;}',writable,False),
 ('local-discard','static void f(const char *p){p@;}',discard,False),
 ('local-early-lex','static inline void f(const char *p){@_Atomic int x;}',
  'C keyword outside the implemented grammar',True),
 ('local-early-pp','static void f(const char *p){}\n#@error sentinel','unsupported preprocessing directive',True),
]
for name,marked,reason,same in local_refusals:
    _,row=rejected(name,marked,reason,exact_old=public_old if same else None)
    rows.append(row)
promoted,row=rejected('local-other-pointer','static inline void f(@const unsigned char *p){}',
                      legacy,compiler=local_old,exact_old=public_old)
assert sha(promoted['bad.h'])=='6f233d6fbe8e299e14974952f1142a2ddd20f0327d0a6b5d88dc7dc83b56678b'
assert sha(promoted['unit.c'])=='768fb1b78b3345201fca7be13fbc7816a2cc1df2718955e12176461f3555634a'
assert sha(read(out/'local-other-pointer','unit.d'))=='ef344d4e389229fe45266a9f15ad00939370e019ead4fb397976a8ac781e0033'
assert row['error']==dict(file='bad.h',line=2,column=22,reason=legacy)
(out/'local-other-pointer'/'old.err').write_text(f'bad.h:2:22: error: {legacy}\n')
admit('migrated-local-other-pointer',promoted,shape=char_shape,shape_compiler=local_old,
      reference_flags=('-Wno-unused-parameter','-Wno-unused-function'))
local_result=dict(fixtures=len(rows)-start_rows,rejects=len(local_refusals),historicalAdmissions=2,
                  source=sha(original),object=sha(actual['local-original']),stack=sha(actual['local-stack']),
                  originForwards=28,localSlotSeven=28,publicCollisions=28,exactInlineTwin=True,
                  localCalls=local_calls,workerPlannedLinks=len(links)-start_links,oneByteHeaderEdit=True)

uchar_rows,uchar_links=len(rows),len(links)
uchar_shape=dict(shape=char_shape,shape_compiler=local_old)
otter=(here.parents[2]/'otter/src/otter.c').read_bytes()
typedefs=(b'typedef unsigned long u64;\n'
          b'typedef unsigned int u32;\n'
          b'typedef unsigned char u8;\n')
forward=b'static void first_line(const u8 *s, u64 n, u32 k) { if (!k) say_n(s, n); }\n'
typed_bridge=b'void say_n(const u8 *s, u64 n)'
assert all(word.count(line)==1 for line in typedefs.splitlines(keepends=True))
assert otter.count(forward)==otter.count(b'static '+typed_bridge+b' { put(s, n); }')==1
# Authentic first_line only. The bridge is a typed observer, not put.
uchar_original=typedefs+typed_bridge+b';\n'+forward+b'''void line_entry(const u8 *s, u64 n, u32 k) { first_line(s, n, k); }
'''
assert len(uchar_original)==254 and sha(uchar_original)=='262140caab2065ed04184352fc742e5beda1d004d9b65496863bedd21afbd6bc'
raw_source=uchar_original.replace(b'const u8 *',b'const unsigned char *')
alias_source=(typedefs+b'typedef u8 byte;\ntypedef byte leaf;\n'+uchar_original[len(typedefs):]).replace(
    b'const u8 *',b'const leaf *')
for name,fixture,line,key in (
    ('uchar-original',uchar_original,4,b'const u8 *s'),
    ('uchar-raw',raw_source,4,b'const unsigned char *s'),
    ('uchar-alias',alias_source,6,b'const leaf *s'),
):
    d=out/(name+'-old')
    write(d,{'unit.c':fixture})
    r=run([local_old,*opts],d,settings=strict,status=1)
    assert not r.stdout and r.stderr==f'unit.c:{line}:12: error: {legacy}\n'.encode()
    assert not list(d.glob('unit.[od]'))
    (d/'old.err').write_bytes(r.stderr)
    new_d=admit(name,{'unit.c':fixture},modes=(0,2),locate=(key,'unit.c',line,12),**uchar_shape)
    assert read(new_d,'unit.i')==fixture
stock_obj=actual['uchar-original']
assert len(stock_obj)==1056 and sha(stock_obj)=='94f8f0a9ae0a41b714dc207acacb475f227c3bfd0453d79879b63921ce5079b7'
assert stock_obj==actual['uchar-raw']==actual['uchar-alias']
code,secs,syms,rels,ops=instructions(out/'uchar-original',{
    0x1f:'8b 85 ec ff ff ff',0x2f:'0f 84 22 00 00 00',
    0x39:'48 8b 85 f8 ff ff ff',0x44:'48 8b 85 f0 ff ff ff',
    0x52:'e8 00 00 00 00',0x7c:'48 8b 85 f8 ff ff ff',
    0x87:'48 8b 85 f0 ff ff ff',0xa1:'e8 5a ff ff ff',
},['say_n'])
assert next(s['info'] for s in secs if s['name']=='.symtab')==3
assert [(s['name'],s['bind'],s['value']) for s in syms[2:]]==[
    ('first_line',0,0),('say_n',1,0),('line_entry',1,0x59)]
assert rels[0][0]==0x53

uchar_derivative=uchar_original.replace(b'say_n(s, n);',b'say_n(s, n+ADDITION);')
def uchar_header(edit):
    return f'#define ADDITION {3 if edit else 0}u\r\n'.encode()+uchar_derivative.replace(b'\n',b'\r\n')
for name,edit in (('uchar-header',False),('uchar-edited',True)):
    admit(name,{'unit.c':quoted,'subject.h':uchar_header(edit)},
          locate=(b'const u8 *s','subject.h',5,12),**uchar_shape)
h0,h1=actual['uchar-header'],actual['uchar-edited']
assert len(h0)==len(h1) and [(x,y) for x,y in zip(h0,h1) if x!=y]==[(0,3)]
admit('uchar-wrong-branch',{'unit.c':uchar_original.replace(b'if (!k)',b'if (k)')},**uchar_shape)
admit('uchar-wrong-length',{'unit.c':uchar_original.replace(b') say_n(s, n);',b') say_n(s, n+1UL);')},**uchar_shape)

# Both nominal types in one signature; raw spelling agrees with its
# compatible leaf typedef, not with a different opaque pointer.
admit('uchar-dual',{'unit.c':typedefs+b'''void observe_plain(const char *, u64);
void observe_byte(const u8 *, u64);
void observe_both(const unsigned char *,const char *,u64);
void observe_both(const u8 *a,const char *b,u64 n){
    observe_byte((a),n);
    observe_plain((b),n);
}
'''},modes=(0,2),**uchar_shape)
(out/'uchar-dual-driver.c').write_text('''void observe_both(const unsigned char *,const char *,unsigned long);
static const unsigned char u[]={0xfa,0};
static const char c[]="c";
static int hits,err;
void observe_byte(const unsigned char *p,unsigned long n){
  if(p!=u||n!=0xf234abcdef054321UL||hits++!=0)++err;
}
void observe_plain(const char *p,unsigned long n){
  if(p!=c||n!=0xf234abcdef054321UL||hits++!=1)++err;
}
int main(void){observe_both(u,c,0xf234abcdef054321UL);return err||hits!=2;}
''')
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',out/'uchar-dual-driver.c'])
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',here/'pointer-uchar-driver.c','-o','uchar-driver.o'])
uchar_output=b'28 calls and 112 skips; live high32 equal-byte distinct unsigned-char pointers, null, and full u64 tags OK\n'
(out/'uchar.stdout').write_bytes(uchar_output)
for label in ('uchar-original','uchar-raw','uchar-alias','uchar-header','uchar-edited'):
    link(label,[label],driver='uchar-driver',stdout='uchar.stdout',args=['edited'] if label=='uchar-edited' else [])
    if label in ('uchar-original','uchar-raw','uchar-alias'):
        for mode in (0,2):
            link(f'{label}-gcc{mode}',[],[f'{label}/gcc{mode}.o'],driver='uchar-driver',
                 stdout='uchar.stdout',worker=False)
for label in ('uchar-wrong-branch','uchar-wrong-length'):
    link(label,[label],driver='uchar-driver',stdout='empty.stdout',status=5)
    link(label+'-gcc',[],[f'{label}/gcc0.o'],driver='uchar-driver',stdout='empty.stdout',status=5,worker=False)
link('uchar-dual',['uchar-dual'],driver='uchar-dual-driver',stdout='empty.stdout')
for mode in (0,2):
    link(f'uchar-dual-gcc{mode}',[],[f'uchar-dual/gcc{mode}.o'],driver='uchar-dual-driver',stdout='empty.stdout',worker=False)
make_rebuild(uchar_header,b'int unrelated(void){return 7;}\n','uchar-driver',uchar_output,h0,h1)

uarg='expected matching const unsigned char * argument'
uchar_refusals=[
 ('uchar-char-prototype','void f(const char *);void @f(const unsigned char *);','conflicting parameter type',False,True),
 ('uchar-byte-prototype','typedef unsigned char u8;void f(const u8 *);void @f(const char *);',
  'conflicting parameter type',False,True),
 ('uchar-to-char','void g(const char *);void f(const unsigned char *p){g(p@);}',wrong,False,True),
 ('uchar-from-char','void g(const unsigned char *);void f(const char *p){g(p@);}',uarg,False,True),
 ('uchar-from-long','void g(const unsigned char *);void f(unsigned long p){g(p@);}',uarg,False,True),
 ('uchar-from-null-constant','void g(const unsigned char *);void f(void){g(0UL@);}',uarg,False,False),
 ('uchar-from-pair','struct P{int a,b;};void g(const unsigned char *);void f(struct P p){g(p@);}',uarg,False,True),
 ('uchar-to-int','void g(unsigned long);void f(const unsigned char *p){g(p@);}',integer,False,True),
 ('uchar-signed','void f(@const signed char *p);',legacy,True,False),
 ('uchar-signed-alias','typedef signed char u8;void f(@const u8 *p);',legacy,True,False),
 ('uchar-short','void f(@const unsigned short *p);',legacy,True,False),
 ('uchar-short-alias','typedef unsigned short u8;void f(@const u8 *p);',legacy,True,False),
 ('uchar-long-alias','typedef unsigned long u8;void f(@const u8 *p);',legacy,True,False),
 ('uchar-pair-alias','typedef struct P{int x,y;} u8;void f(@const u8 *p);',legacy,True,False),
 ('uchar-alias-late','void f(@const u8 *p);typedef unsigned char u8;',legacy,True,True),
 ('uchar-ordinary','int u8=1;void f(@const u8 *p);',legacy,True,True),
 ('uchar-cannot-shadow-typedef','typedef unsigned char u8;void f(const u8 *@u8){}',
  'a typedef name cannot be shadowed in this subset',False,False),
 ('uchar-void','void f(@const void *p);',legacy,True,False),
 ('uchar-array','void f(@const unsigned char *p[2]);',legacy,True,False),
 ('uchar-outer-const','void f(@const unsigned char *const p);',legacy,True,False),
 ('uchar-star','void f(@const unsigned char **p);',legacy,True,False),
 ('uchar-local-proto','static inline void f(const unsigned char *p)@;',
  'static inline requires a function definition',False,False),
 ('uchar-main','int main(@const unsigned char *p){return 0;}',
  'const unsigned char * parameters are outside the main entry-point subset',False,False),
 ('uchar-late-callee','void f(const unsigned char *p){@g(p);} void g(const unsigned char *p){}',
  'pointer forwarding requires a visible function declaration',False,True),
 ('uchar-write','void f(const unsigned char *p){p=1@;}',writable,False,False),
 ('uchar-discard','void f(const unsigned char *p){(p)@;}',
  'const unsigned char * values may only be forwarded as call arguments',False,False),
 ('uchar-deref','void f(const unsigned char *p){@*p;}','unsupported or missing expression',False,False),
 ('uchar-truth','void f(const unsigned char *p){if(p@)return;}',integer,False,False),
 ('uchar-return','unsigned long f(const unsigned char *p){return p@;}',integer,False,True),
 ('uchar-return-type','const @unsigned char *f(void);',
  'narrow integer types are supported only in scalar typedef declarations',True,False),
 ('uchar-cast-target','typedef unsigned char u8;unsigned long f(unsigned long x){return (@const u8 *)x;}',
  legacy,True,False),
 ('uchar-lex-first','void f(const unsigned char *p){@_Atomic int x;}',
  'C keyword outside the implemented grammar',True,False),
 ('uchar-pp-first','void f(const unsigned char *p){}\n#@error sentinel',
  'unsupported preprocessing directive',True,False),
]
uchar_refusals.extend((f'uchar-end-{i}',prefix+'void f(@'+tail,legacy,True,False)
 for i,(prefix,tail) in enumerate((
     ('','const'),('','const unsigned'),('','const unsigned char'),('','const unsigned char *'),
     ('','const unsigned char *p'),('typedef unsigned char u8;','const u8 *p'),
 )))
for name,marked,reason,same,refusal in uchar_refusals:
    if name=='uchar-cast-target':
        # Recognizing the exact cast target does not permit returning
        # that pointer as an integer. Preserve the previous CRLF
        # diagnostic and held products for this same later refusal.
        _,previous=rejected(name,marked,reason,compiler=local_old)
        d=out/name
        diag=previous['error']
        write(d/'pre-cursor-cast',{k:read(d,k) for k in (*previous['inputs'],'unit.o','unit.d')})
        write(d/'pre-cursor-cast',{'old.err':
              f"{diag['file']}:{diag['line']}:{diag['column']}: error: {diag['reason']}\n".encode()})
        _,row=rejected(name,marked.replace('@','').replace('*)x;','*)x@;'),integer)
    else:
        _,row=rejected(name,marked,reason,exact_old=local_old if same else None,ref_reject=refusal)
    rows.append(row)

# Same path, same length, same use coordinates: terminal type or presence
# of the typedef is authoritative, never a retained previous decision.
head=uchar_header(False)
needle=b'typedef unsigned char u8;'
for name,replacement in (('uchar-rebound-signed',b'typedef signed   char u8;'),
                         ('uchar-rebound-absent',b' '*len(needle))):
    bad=head.replace(needle,replacement)
    assert bad!=head and len(bad)==len(head) and bad.index(b'const u8 *s')==head.index(b'const u8 *s')
    d=out/name
    dep=b'unit.o: unit.c subject.h\n'
    files={'unit.c':quoted,'subject.h':bad}
    write(d,{**files,'unit.o':h0,'unit.d':dep})
    reject=run([cli,*opts],d,settings=strict,status=1)
    assert not reject.stdout and reject.stderr==f'subject.h:5:12: error: {legacy}\n'.encode()
    assert read(d,'unit.o')==h0 and read(d,'unit.d')==dep
    assert not list(d.glob('.cozaic-*.tmp'))
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file='subject.h',line=5,column=12,reason=legacy)))

uchar_result=dict(fixtures=len(rows)-uchar_rows,rejects=len(uchar_refusals)+2,historicalAdmissions=1,
                  source=sha(uchar_original),object=sha(stock_obj),invocations=140,selectedCalls=28,
                  skips=112,fullLengthTags=7,distinctLiveHigh32=True,exactRawAliasTwins=True,
                  bothWrongValueControls=True,workerPlannedLinks=len(links)-uchar_links)
record=dict(fixtures=start_rows,rejects=len(unchanged)+len(new)-2,
            exactOldRejections=len(unchanged)-1,mutablePrototypeAdmission=True,
            original=sha(source),object=sha(actual['original']),stack=sha(actual['stack']),
            rdx=64,registerStackPairs=256,scalarEffects=256,distinctLiveEqualBytes=True,
            high32Present=True,acceptsIncomingNull=True,linkCombinations=9,oldShapeEqual=True,
            swapDetected=True,make='4.4.1',gcc=version,stackCap=16,selectiveHeaderRebuild=True,
            local=local_result,uchar=uchar_result)
for filename,content in (('native.json',record),('manifest.json',rows),('links.json',links)):
    (out/filename).write_text(json.dumps(content,indent=2)+'\n')
print(json.dumps(record))
