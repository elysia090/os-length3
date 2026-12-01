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
for name in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+name,required=True,type=Path)
a=p.parse_args()
cli,old,root,out=(getattr(a,k).resolve() for k in ('compiler','baseline','reference_root','results'))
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
full_output=b'64 RDX pointers, 256 register/stack swaps, 256 scalar effects, high distinct same-content buffers and null OK\n'
actual={}


def admit(name,files,*,modes=(0,),locate=None):
    d=out/name
    write(d,files)
    pp=run([cli,'-E','-P','unit.c'],d,settings=strict).stdout
    assert pp==run([old,'-E','-P','unit.c'],d,settings=strict).stdout
    (d/'unit.i').write_bytes(pp)
    run([cli,*opts],d,settings=strict)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert read(d,'unit.d')==dep
    for mode in modes:
        run([*ref,f'-O{mode}','-Wall','-Wextra','-Werror',*opts,
             '-MT','unit.o','-MF','ref.d','-o',f'gcc{mode}.o'],d)
        assert read(d,'ref.d')==dep
    # These old integer objects are byte/shape references only. Never link
    # them to a pointer prototype or execute them as pointer programs.
    carrier=d/'unlinked-carrier'
    write(carrier,{k:erase(v) for k,v in files.items()})
    run([old,*opts],carrier,settings=strict)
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


src=here.parent.parent/'src'
typedef=b'typedef unsigned U32;\n'
body=b'void pp_macro_error(U32 file,U32 off,const char *reason){error(file,off,reason);}\n'
bridge=b'void error(U32 file, U32 off, const char *msg)'
pp=(src/'preprocess.c').read_bytes()
assert (src/'pp_lex.h').read_bytes().count(typedef)==1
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

# Existing maximum arity, including R9, stack slots 7/8 and last slot 16.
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
run([*ref,'-O2','-Wall','-Wextra','-Werror','-c',here/'pointer_driver.c','-o','driver.o'])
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

with tempfile.TemporaryDirectory(prefix='cozaic-pointer-make-') as temp:
    d=Path(temp)
    write(d,{'unit.c':quoted,'subject.h':header(0),'stack.c':stack,
             'driver.o':read(out,'driver.o')})
    (d/'Makefile').write_text('''app: unit.o stack.o driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d stack.d
''')
    for f in d.iterdir():os.utime(f,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cli),'LINKER='+ld]
    run(cmd,d);assert run(['./app'],d).stdout==full_output;run([*cmd,'-q'],d)
    for i,salt in ((1,1),(3,0)):
        t=1700000000+i
        products=('app','unit.o','stack.o','driver.o')
        for f in products:os.utime(d/f,(t,t))
        (d/'subject.h').write_bytes(header(salt));os.utime(d/'subject.h',(t+1,t+1))
        run([*cmd,'-q'],d,status=1);run(cmd,d)
        assert run(['./app',*(['edited'] if salt else [])],d).stdout==full_output
        run([*cmd,'-q'],d)
        assert {f for f in products if (d/f).stat().st_mtime_ns!=t*10**9}=={'unit.o','app'}
        assert read(d,'unit.o')==actual['edited' if salt else 'header']
        assert read(d,'unit.d')==b'unit.o: unit.c subject.h\n'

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
 ('static','@static void f(const char *p){}','only file-scope static inline function definitions are supported'),
 ('static-inline','static inline void f(@const char *p){}',legacy),
 ('lex-first','void f(const char *p){@float x;}','C keyword outside the implemented grammar'),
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
 ('parameter-cap','void f('+params+',@const char *last);','too many parameters'),
 ('argument-cap','void g('+types+');'+body_of('@g('+','.join(['p']*17)+');'),'too many call arguments'),
]
for name,marked,reason in unchanged+new:
    assert marked.count('@')==1
    at=marked.index('@'); line=2+marked[:at].count('\n');col=at-marked.rfind('\n',0,at)
    files={'unit.c':b'#include "bad.h"\r\n',
           'bad.h':('// physical prefix\n'+marked.replace('@','')+'\n').replace('\n','\r\n').encode()}
    d=out/name
    held=b'unit.o: unit.c held.h\n'
    write(d,{**files,'unit.o':actual['original'],'unit.d':held})
    expected=f'bad.h:{line}:{col}: error: {reason}\n'.encode()
    reject=run([cli,*opts],d,settings=strict,status=1)
    assert not reject.stdout and reject.stderr==expected,(name,reject.stderr,expected)
    if (name,marked,reason) in unchanged:
        before=run([old,*opts],d,settings=strict,status=1)
        assert not before.stdout and before.stderr==expected,(name,before.stderr,expected)
    if name.startswith('prototype-'):
        run([*ref,'-fsyntax-only','unit.c'],d,status=1)
    assert read(d,'unit.o')==actual['original'] and read(d,'unit.d')==held
    assert not list(d.glob('.cozaic-*.tmp'))
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file='bad.h',line=line,column=col,reason=reason)))

record=dict(fixtures=len(rows),rejects=len(unchanged)+len(new),exactOldRejections=len(unchanged),
            original=sha(source),object=sha(actual['original']),stack=sha(actual['stack']),
            rdx=64,registerStackPairs=256,scalarEffects=256,distinctLiveEqualBytes=True,
            high32Present=True,acceptsIncomingNull=True,linkCombinations=9,oldShapeEqual=True,
            swapDetected=True,make='4.4.1',gcc=version,stackCap=16,selectiveHeaderRebuild=True)
for filename,content in (('native.json',record),('manifest.json',rows),('links.json',links)):
    (out/filename).write_text(json.dumps(content,indent=2)+'\n')
print(json.dumps(record))
