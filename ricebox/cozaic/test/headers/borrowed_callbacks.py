#!/usr/bin/env python3
"""Replay typed memory dispatch and fixed SysV callback boundaries."""
from argparse import ArgumentParser
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text

p=ArgumentParser(description=__doc__)
for k in ('compiler','baseline','reference-root','tokenizer','results'):
    p.add_argument('--'+k,type=Path,required=True)
a=p.parse_args()
cli,old,root,tokenizer,out=(v.resolve() for v in
    (a.compiler,a.baseline,a.reference_root,a.tokenizer,a.results))
env={**os.environ,'LC_ALL':'C','SOURCE_DATE_EPOCH':'1700000000'}
for key in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES','MFLAGS',
            'GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(key,None)
empty={**env,'PATH':''}
gcc,make=root/'usr/bin/gcc',root/'usr/bin/make'
linker=env.get('CC_LINKER','cc')
args=['-MMD','-c','unit.c']
held_dep=b'unit.o: previously-held.h\n'
rows,links=[],[]

def sha(b):
    return sha256(b).hexdigest()

def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for name,blob in files.items():
        (d/name).write_bytes(blob)

def run(cmd,d=out,*,status=0,options=env):
    d.mkdir(parents=True,exist_ok=True)
    r=subprocess.run([str(v) for v in cmd],cwd=d,env=options,capture_output=True,timeout=30)
    assert status is None or r.returncode==status,(cmd,d,r.returncode,r.stdout,r.stderr)
    return r

def pp(binary,d):
    r=run([binary,'-E','-P','unit.c'],d,options=empty)
    assert not r.stderr
    return r.stdout

def tokens(data,d):
    write(d,{'tokens.i':data})
    r=run([tokenizer,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens','tokens.i'],d)
    ls=r.stderr.splitlines()
    assert all(b'\tLoc=<' in line for line in ls)
    return [line.split(b'\t',1)[0] for line in ls if not line.startswith(b'eof ')]

def diag(data):
    m=re.fullmatch(r'([^:]+):(\d+):(\d+): error: ([^\n]+)\n',data.decode())
    assert m,data
    return dict(file=m[1],line=int(m[2]),column=int(m[3]),reason=m[4])

target=run([gcc,'-dumpmachine']).stdout.strip().decode()
version=run([gcc,'-dumpfullversion']).stdout.strip().decode()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror','-march=x86-64']

word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert len(word)==3908 and sha(word)=='b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
otter=(here.parents[2]/'otter/src/otter.c').read_bytes()
assert sha(otter)=='e591e6b5540079198f580537b9ed6536a9f06d7ae9659fca173ffde413fbbe28'
original=b''.join(otter.splitlines(keepends=True)[210:214])
assert len(original)==100 and sha(original)=='e0087bc7f288c9f329db1b8b232352eaacd80e0c2d96148af418abb68167ffc7'
header=b'#include "word.h"\n'
dispatch=header+b'''u32 dispatch_line(const u8 *s, u32 n, u32 k,
                  void (*each)(const u8 *, u64, u32)) {
  if (n < 3u || n > 64u) return 0u;
  if (s[0u] != '>' || s[1u] != ' ' || line_in(s + 2u, n - 2u)) return 0u;
  each(s + 2u, n - 2u, k);
  return 1u;
}
'''
peer=header+b'void say(const char *);\nvoid say_n(const u8 *,u64);\n'+original+\
     b'void otter_peer(const u8 *s,u64 n,u32 k){line_described(s,n,k);}\n'
assert sha(dispatch)=='8e3ce6c966e8003fa7d8a8039396d5b487a4c496a783c3cdbf0df30b97bae469'
assert sha(peer)=='ec6f13553c268116965376fb662e566cb7e9adf448d4fcaa41e6d6c30fccd0b1'
# Not an equivalent execution: the diagnostic-only control changes target selection.
direct=dispatch.replace(header,header+b'void only_for_predecessor(const u8 *,u64,u32);\n',1)\
      .replace(b', u32 k,\n                  void (*each)(const u8 *, u64, u32)',b', u32 k')\
      .replace(b'  each(',b'  only_for_predecessor(')
assert sha(direct)=='221b3d482ce6e99913ba54c91861dfe11025d0c49332190e4c5106be8a6bbd14'
edit=dispatch.replace(b"s[0u] != '>'",b"s[0u] != '!'")
assert len(edit)==len(dispatch) and sum(x!=y for x,y in zip(edit,dispatch))==1
stock=lambda fragment:{'unit.c':fragment,'word.h':word}
pressure=(here/'callback_pressure.c').read_bytes()
void_scope='borrowed callback requires a complete discarded call statement'
as_argument='passing a callback argument is outside the subset'
old_type='expected int, unsigned int, or declared type name'

def positive(name,files,*,count=None,previous=None,location=None):
    d=out/name
    write(d,files)
    dense=pp(cli,d)
    assert dense==pp(old,d),name
    if previous:
        prior=run([old,*args],d,options=empty,status=1)
        assert diag(prior.stderr)==previous and not prior.stdout and not list(d.glob('unit.[od]'))
        write(d,{'old.err':prior.stderr})
    if count is not None:
        reference=run([*ref,'-E','-P','unit.c'],d).stdout
        assert len(tokens(dense,d))==count and tokens(dense,d)==tokens(reference,d)
    run([cli,*args],d,options=empty)
    dep=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==dep
    write(d,{'unit.i':dense})
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if location:
        f,l,c=location
        row.update(locate=[dense.index(b'void (*each)')],locations=[dict(file=f,line=l,column=c)])
    rows.append(row)
    return (d/'unit.o').read_bytes()

old_dispatch=dict(file='unit.c',line=3,column=19,reason=old_type)
peer_o=positive('peer',stock(peer),count=950)
assert sha(peer_o)=='e00cf40e7c73d71611cd2578527fc4b599a1978be5eb77c62437fdf98beae2c8'
run([old,*args,'-o','old.o'],out/'peer',options=empty)
assert (out/'peer/old.o').read_bytes()==peer_o
dispatch_o=positive('dispatch',stock(dispatch),count=964,previous=old_dispatch,location=('unit.c',3,19))
crlf=dispatch.replace(b'\n',b'\r\n')
assert positive('crlf',stock(crlf),count=964,previous=old_dispatch,location=('unit.c',3,19))==dispatch_o
leaf=crlf.split(b'\r\n',1)[1]
quoted={'unit.c':header+b'#include "subject.h"\n','word.h':word,'subject.h':leaf}
assert positive('quoted',quoted,count=964,
                previous=dict(file='subject.h',line=2,column=19,reason=old_type),
                location=('subject.h',2,19))==dispatch_o
edit_o=positive('edited',stock(edit),count=964)
assert edit_o!=dispatch_o
pressure_o=positive('pressure',{'unit.c':pressure})
control_o=positive('direct-control',stock(direct),count=961)
assert sha(control_o)=='39a649179885a650686d63efccb4431d1be25a8685c4480aef6ddcf253044ca1'
run([old,*args,'-o','old.o'],out/'direct-control',options=empty)
assert (out/'direct-control/old.o').read_bytes()==control_o

def from_object(name):
    file=out/name/'unit.o'
    raw,s,sym,rel=read_et_rel(file)
    text=section_bytes(raw,s[1])
    ins=decode_text(file,text)
    fn={r['name']:r for r in sym if r['type']==2 and r['section']==1}
    spans={k:[(at,text[at:at+n],frag) for at,(n,frag) in sorted(ins.items())
               if f['value']<=at and at+n<=f['value']+f['size']] for k,f in fn.items()}
    return spans,fn,sym,rel
code,fn,sym,rel=from_object('dispatch')
prior,pfn,_,_=from_object('direct-control')
assert code.keys()==prior.keys() and len(code)==16
assert all(code[k]==prior[k] and fn[k]==pfn[k] for k in code if k!='dispatch_line')
assert not rel and {s['name'] for s in sym if s['bind']==1}=={'dispatch_line'}
rows_dispatch=code['dispatch_line']
at,=[at for at,blob,text in rows_dispatch if blob==b'\xff\x55\xe8'
     and text=='call QWORD PTR [rbp-0x18]']
calls=[(pos,blob) for pos,blob,text in rows_dispatch if len(blob)==5 and blob[0]==0xe8]
pos,blob=calls[0]
assert len(calls)==1 and pos<at and pos+5+int.from_bytes(blob[1:],'little',signed=True)==fn['line_in']['value']
cold,_,psym,prel=from_object('pressure')
assert {psym[info>>32]['name'] for _,info,_ in prel}=={'hook_long','hook_word'}
assert all((info&0xffffffff)==4 and add==-4 for _,info,add in prel)
assert [blob for _,blob,text in cold['stack_seven'] if text.startswith('call QWORD PTR')] == [b'\xff\x55\xc8']
assert [blob for _,blob,text in cold['stack_sixteen'] if text.startswith('call QWORD PTR')] == [b'\xff\x55\x80']
for k,offset in [('stack_seven','0x10'),('stack_sixteen','0x58')]:
    assert any(text==f'mov rax,QWORD PTR [rbp+{offset}]' for _,_,text in cold[k]),k
assert [(b,t) for _,b,t in cold['shadow'] if t.startswith('call QWORD PTR')]==[(b'\xff\x55\xf0','call QWORD PTR [rbp-0x10]')]
assert 'target' not in {s['name'] for s in psym}
assert len([s for s in psym if s['name']=='local_shape' and s['bind']==0])==1
assert [blob for _,blob,text in cold['choose'] if text.startswith('call QWORD PTR')]==[b'\xff\x55\xe8',b'\xff\x55\xe0']

types=b'typedef unsigned char u8;typedef unsigned int u32;typedef unsigned long u64;\n'
formal=b'void (*each)(const u8 *,u64,u32)'
common=types+b'void f(const u8 *s,'+formal+b')'
agree=types+b'''void bridge(void (*first)(const u8 *,u64,u32));
void bridge(void (*second)(const unsigned char *,unsigned long,unsigned int));
void keep(void) {}
'''
positive('signature-agree',{'unit.c':agree})
run([*ref,'-c','unit.c','-o','gcc.o'],out/'signature-agree')
raw=[]
def negative(name,source,reason,*,same=False,needle=None):
    d=out/name
    write(d,{'unit.c':source,'unit.o':peer_o,'unit.d':held_dep})
    r=run([cli,*args],d,options=empty,status=1)
    prev=run([old,*args],d,options=empty,status=1)
    assert not r.stdout and not prev.stdout
    if same:assert r.stderr==prev.stderr,(name,r.stderr,prev.stderr)
    got=diag(r.stderr)
    assert got['reason']==reason,(name,got,reason)
    assert (d/'unit.o').read_bytes()==peer_o and (d/'unit.d').read_bytes()==held_dep
    assert not list(d.glob('.cozaic-*.tmp'))
    write(d,{'old.err':prev.stderr,'new.err':r.stderr})
    rows.append(dict(name=name,inputs=['unit.c'],phase='object',error=got))
    if needle:
        data=pp(cli,d)
        assert data in (source,source+b'\n')
        at=data.index(needle)
        assert at==sum(map(len,data.splitlines(keepends=True)[:got['line']-1]))+got['column']-1
        raw.append(dict(name=name,text=data.decode(),at=at,why=reason))

for name,head in [('same-width-rank',b'unsigned long long,unsigned int'),
                  ('same-width-sign',b'unsigned long,int')]:
    src=agree+b'void bridge(void (*third)(const unsigned char *,'+head+b'));\n'
    negative(name,src,'conflicting parameter type')
    r=run([*ref,'-c','unit.c','-o','gcc.o'],out/name,status=1)
    assert b'conflicting types for' in r.stderr and not (out/name/'gcc.o').exists()
cases=(
 ('bad-byte-view',types+b'void f(void (*c)(const char *,u64,u32));',
    'borrowed callback requires a const unsigned char * first parameter'),
 ('bad-rank',types+b'void f(void (*c)(const u8 *,unsigned short,u32));',
    'borrowed callback requires an integer second parameter'),
 ('bad-tail',types+b'void f(void (*c)(const u8 *,u64,const u8 *));',
    'borrowed callback requires an integer third parameter'),
 ('abstract',types+b'void f(void (*)(const u8 *,u64,u32));',
    'expected a borrowed callback parameter name'),
 ('nested-name',types+b'void f(void (*c)(const u8 *s,u64,u32));',
    'expected , after borrowed callback byte view'),
 ('extra-type',types+b'void f(void (*c)(const u8 *,u64,u32,u32));',
    'expected ) after three borrowed callback parameter types'),
 ('missing-type',types+b'void f(void (*c)(const u8 *,u64));',
    'expected , after borrowed callback second parameter'),
 ('unterminated-declarator',types+b'void f(void (*',
    'expected a borrowed callback parameter name'),
 ('entry-type',types+b'int main('+formal+b'){return 0;}',
    'borrowed callbacks are outside the main entry-point subset'),
 ('local-object',types+b'void f(void){void (*each)(const u8*,u64,u32);}',
    old_type),
 ('bare',common+b'{each;}',
    void_scope),
 ('forward',types+b'void take('+formal+b');'+common[len(types):]+b'{take(each);}',
    void_scope),
 ('integer-actual',types+b'void take('+formal+b');void f(void){take(1);}',
    as_argument),
 ('integer-before-visible',types+b'void f(void){take(1);}void take('+formal+b');',
    as_argument),
 ('data-actual',types+b'void take('+formal+b');void f(const u8*s){take(s);}',
    as_argument),
 ('compare',common+b'{if(each) return;}',
    void_scope),
 ('grouped-callee',common+b'{(each)(s,1ul,2u);}',
    void_scope),
 ('postfix',common+b'{each(s,1ul,2u)++;}',
    void_scope),
 ('value-tail',common+b'{each(s,1ul,2u)+1;}',
    void_scope),
 ('nested-void-operand',types+b'void take(int);'+common[len(types):]+b'{take(each(s,1ul,2u));}',
    void_scope),
 ('for-update',common+b'{for(;0;each(s,1ul,2u)){} }',
    void_scope),
 ('wrong-count',common+b'{each(s,1ul);}',
    'wrong number of call arguments'),
 ('wrong-view',common+b'{each(0,1ul,2u);}',
    'expected matching const unsigned char * argument'),
 ('wrong-word',common+b'{each(s,s,2u);}',
    'expected an integer value'),
 ('no-semicolon',common+b'{each(s,1ul,2u)}',
    void_scope),
 ('shadow-scalar',common+b'{{int each=0;each(s,1ul,2u);}}',
    'a local scalar cannot be called'),
 ('late-invalid',common+b'{each(s,1ul,2u);each(s,2ul,3u)}',
    void_scope),
 ('too-many-parameters',types+b'void f('+formal+b','+
        b','.join(f'u64 a{i}'.encode() for i in range(16))+b');',
    'too many parameters'),
)
for name,source,reason in cases:
    marker={'no-semicolon':b'}','late-invalid':b'}','wrong-count':b'each(s,1ul);'}.get(name)
    negative(name,source,reason,needle=marker)
negative('old-local-scalar-call',b'void f(void){int each=0;each();}',
         'a local scalar cannot be called',same=True)
negative('old-zero-parameter-fence',b'int f(){return 0;}', 'use (void) for a zero-argument prototype',same=True)

# Same actual C types in all components. The test linker consumes
# ordinary ET_REL objects; no integer-generated target or unsafe input.
for t,driver_name in [('line','callback_driver.c'),('pressure','callback_pressure_driver.c')]:
    write(out,{t+'-driver.c':(here/driver_name).read_bytes()})
    for flags in (0,2):
        run([*ref,f'-O{flags}','-c',t+'-driver.c','-o',f'{t}-driver{flags}.o'])
expected_line=b'10258 typed bounded dispatch cases; 2852 callbacks, 7406 skips, both target bodies\n'
expected_pressure=b'896 typed stack, nominal rank, shadow and once-only callback checks\n'
write(out,{'line.stdout':expected_line,'pressure.stdout':expected_pressure})
for name in ('peer','dispatch','edited','pressure'):
    for opt in (0,2):
        run([*ref,f'-O{opt}','-c','unit.c','-o',f'gcc{opt}.o'],out/name)

matrix=0
for target_case in ('dispatch','edited','pressure'):
    d=out/target_case
    signature='pressure' if target_case=='pressure' else 'line'
    for target_obj in ('unit.o','gcc0.o','gcc2.o'):
        for peer_obj in (('unit.o','gcc0.o','gcc2.o') if signature=='line' else (None,)):
            for opt in (0,2):
                drv=f'{signature}-driver{opt}.o'
                for placement in ('pie','no-pie'):
                    av=['pie'] if placement=='pie' else []
                    exe=d/f'app-{matrix}'
                    libraries=[out/'peer'/peer_obj] if peer_obj else []
                    run([linker,'-'+placement,out/drv,d/target_obj,*libraries,'-o',exe],d)
                    if target_case=='edited':
                        fail=run([exe,*av],d,status=1)
                        assert not fail.stdout and not fail.stderr
                        if target_obj=='unit.o' and peer_obj=='unit.o':
                            links.append(dict(name=target_case,driver=drv,peer=peer_obj,abi=placement,args=av,status=1))
                        av=[*av,'edited']
                    result=run([exe,*av],d)
                    assert not result.stderr and result.stdout==(expected_line if signature=='line' else expected_pressure)
                    if target_obj=='unit.o':
                        links.append(dict(name=target_case,driver=drv,peer=peer_obj,abi=placement,args=av,status=0))
                    matrix+=1
assert matrix==84

# Build the same dispatcher/peer with separate unchanged unit files.
# Change and restore only the scratch dispatcher marker; word.h stays pristine.
d=out/'make'
write(d,{'dispatch.c':dispatch,'peer.c':peer,'word.h':word,'driver.o':(out/'line-driver2.o').read_bytes(),
         'Makefile':b'''all: verify
verify: dispatch.o peer.o driver.o
\t$(LD) $^ -o $@
%.o: %.c
\t$(CC) -MMD -c $<
-include dispatch.d peer.d
'''})
cmd=[make,'--no-print-directory',f'CC={cli}',f'LD={linker}']
first=run(cmd,d).stdout
assert b'-c dispatch.c' in first and b'-c peer.c' in first
assert (d/'dispatch.d').read_bytes()==b'dispatch.o: dispatch.c word.h\n'
assert (d/'peer.d').read_bytes()==b'peer.o: peer.c word.h\n'
assert (d/'peer.o').read_bytes()==peer_o
assert run([d/'verify'],d).stdout==expected_line
peer_time=(d/'peer.o').stat().st_mtime_ns
for src,obj,av in [(edit,edit_o,['edited']),(dispatch,dispatch_o,[])]:
    run([*cmd,'-q'],d)
    write(d,{'dispatch.c':src})
    run([*cmd,'-q'],d,status=1)
    second=run(cmd,d).stdout
    assert b'-c dispatch.c' in second and b'-c peer.c' not in second and b'-o verify' in second
    assert (d/'peer.o').stat().st_mtime_ns==peer_time and (d/'peer.o').read_bytes()==peer_o
    assert (d/'dispatch.o').read_bytes()==obj and (d/'dispatch.d').read_bytes()==b'dispatch.o: dispatch.c word.h\n'
    assert run([d/'verify',*av],d).stdout==expected_line
    if av:assert not run([d/'verify'],d,status=1).stdout
    run([*cmd,'-q'],d)

report=dict(headerSHA=sha(word),otterBodySHA=sha(original),dispatchSHA=sha(dispatch_o),peerSHA=sha(peer_o),
            editedSHA=sha(edit_o),pressureSHA=sha(pressure_o),oldNamedControlSHA=sha(control_o),
            dispatchTokens=964,peerTokens=950,unchangedWordBodies=15,expectedNativeLinks=matrix,
            callbackAt=at,ordinaryCallAt=pos,reachedCalls=2852,skips=7406,lineCases=10258,
            pressureCases=896,selectiveMake=True,fixtures=len(rows),workerLinks=len(links))
for name,obj in [('manifest',rows),('links',links),('raw',raw),('native',report)]:
    write(out,{name+'.json':(json.dumps(obj,indent=2)+'\n').encode()})
print(json.dumps(report))
