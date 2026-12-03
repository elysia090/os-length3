#!/usr/bin/env python3
"""Check closed unsigned-long for updates on the current and exact parent trees."""
import argparse
from hashlib import sha256
from itertools import product
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import words_frontier as frontier

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes

parser = argparse.ArgumentParser(description=__doc__)
for flag in ('compiler', 'baseline', 'reference-root', 'tokenizer', 'results'):
    parser.add_argument('--' + flag, type=Path, required=True)
a = parser.parse_args()
cli, old, root, clang, out = (getattr(a, n).resolve() for n in
                              ('compiler', 'baseline', 'reference_root', 'tokenizer', 'results'))
out.mkdir(parents=True, exist_ok=False)
env = {k: v for k, v in os.environ.items() if k not in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT',
                                                        'MAKEFLAGS', 'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH': ''}
gcc, make = (root/'usr/bin'/x for x in ('gcc','make'))
target = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), '-B'+str(root/'usr/libexec/gcc'/target/'16.2.0')+'/',
       '-B'+str(root/'usr/bin')+'/', '-std=c17', '-pedantic-errors']
compile_unit = ('-MMD', '-c', 'unit.c')
width_error = '64-bit integer operation outside scalar transport'
bad_update = 'invalid for update'

def run(argv, d=out, status=0, settings=env):
    r = subprocess.run(list(map(str, argv)), cwd=d, env=settings, capture_output=True, timeout=45)
    assert r.returncode == status, (d,argv,r.returncode,r.stdout,r.stderr)
    return r

assert run([gcc,'-dumpmachine']).stdout == target.encode()+b'\n'
assert run([gcc,'-dumpfullversion']).stdout == b'16.2.0\n'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')

word = (here.parents[2]/'toolchain/word.h').read_bytes()
assert sha256(word).hexdigest() == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
otter = (here.parents[2]/'otter/src/otter.c').read_bytes().splitlines(keepends=True)
starts, loop = b''.join(otter[34:38]), otter[202]
assert b'j++) if (starts((const char *)p + j, "<http"))' in loop
words = (b'typedef unsigned char u8; typedef unsigned int u32; typedef unsigned long u64;\n'
         b'static int ja;\nu8 *page(const char *, const char *, u64 *);\n'+starts+b'\n'+b''.join(otter[191:209])+
         b'\nu32 word_page_entry(int mode, const char *s, void (*callback)(const u8 *,u64,u32)) { ja=mode;return words_of(s,callback); }\n')
assert sha256(words).hexdigest() == '46d31e01a266e0d30f918189e3705d7e9121634e89dd397f018650c161d034ca'
unit = (b'#include "word.h"\n#include "delta.h"\n'+starts+
        b'int has_link(u8 *src,u64 i,u64 e){\n  u8 *p=src; int link=0;\n'+loop+b'  return link+DELTA;\n}\n')
options = {'word.h':word,'delta.h':b'#define DELTA 0\n'}
edited = {**options, 'delta.h':b'#define DELTA 1\n'}
pressure = br'''typedef unsigned long u64;
void step_seen(unsigned,u64 *,u64);
u64 update_trace(u64 seed,unsigned n,unsigned skip,unsigned stop,unsigned flags) {
  u64 a=seed;
  for(unsigned k=0u;k<n;k++, step_seen(3u,&a,a), a++, step_seen(4u,&a,a), a++) {
    if(k==stop) { if(flags&2u) { step_seen(7u,&a,a); return a; } break; }
    if(k==skip) continue;
    step_seen(1u,&a,a);
    { u64 a=23UL; step_seen(2u,&a,a); }
  }
  step_seen(6u,&a,a);
  return a;
}
'''
for extent in (128,136):
    n = extent//8-2  # one qword formal, n neighbors, then the counter
    pressure += f'u64 update{extent}(u64 start){{\n'.encode()
    pressure += b''.join(f'  u64 g{i}=start+{i}UL;\n'.encode() for i in range(1,n+1))
    pressure += (f'  u64 x=start; u64 after=start+71UL;\n'
                 f'  for(unsigned k=0u;k<1u;x++,k++) ;\n'
                 f'  if(g{n}!=start+{n}UL || after!=start+71UL) return start;\n'
                 f'  return x;\n}}\n').encode()

# Exercise old co-located effects without admitting them in a new context.
control = br'''typedef unsigned long u64;
unsigned dword(unsigned v) { for(unsigned k=0u; k<3u; v++,k++) ; return v; }
u64 qword(u64 v) { u64 x=v; x++; return x; }
int chars(const char *p,const char *q) { p++,q++; return *p-*q; }
void cursor(const unsigned char *p,unsigned n) { for(;n;--n,p+=1) if(p[0u]) break; }
'''
rows, links, raw, objects = [], [], [], {}
hold_dep = b'unit.o: prior.c stored.h\n'

def mark(src, needle, delta):
    assert src.count(needle) == 1, needle
    i = src.index(needle)+delta
    return src[:i]+b'@'+src[i:]

def diagnostic(src, reason, file='unit.c'):
    assert src.count(b'@') == 1
    i = src.index(b'@')
    return dict(file=file,line=src.count(b'\n',0,i)+1,column=i-src.rfind(b'\n',0,i),reason=reason)

def assert_failure(tool, d, err):
    wants = '{file}:{line}:{column}: error: {reason}\n'.format(**err).encode()
    r = run([tool,*compile_unit],d,1,strict)
    assert not r.stdout and r.stderr == wants, (d,tool,r.stderr,wants)

def prepare(name, files):
    d = out/name
    for k,v in files.items():
        f = d/k
        f.parent.mkdir(parents=True,exist_ok=True)
        f.write_bytes(v)
    pp = run([cli,'-E','-P','unit.c'],d,settings=strict).stdout
    assert run([old,'-E','-P','unit.c'],d,settings=strict).stdout == pp
    (d/'unit.i').write_bytes(pp)
    return d, pp

def tokens(d, name):
    ds = run([clang,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens',name],d).stderr.splitlines()
    assert ds and ds[-1].startswith(b'eof ') and all(b'\tLoc=<' in t for t in ds)
    return [t.split(b'\t',1)[0] for t in ds[:-1]]

def admit(name, source, extras=None):
    body = source.replace(b'@',b'')
    files = {'unit.c':body, **(extras or {})}
    d,_ = prepare(name,files)
    if b'@' in source:
        assert_failure(old,d,diagnostic(source,width_error))
        assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
    run([cli,*compile_unit],d,settings=strict)
    obj,dep = (d/'unit.o').read_bytes(),(d/'unit.d').read_bytes()
    assert dep == ('unit.o: '+' '.join(files)+'\n').encode()
    if b'@' not in source:
        run([old,'-MMD','-MT','unit.o','-c','unit.c','-o','old.o'],d,settings=strict)
        assert (d/'old.o').read_bytes() == obj and (d/'old.d').read_bytes() == dep
    (d/'gcc.i').write_bytes(run([*ref,'-E','-P','unit.c'],d).stdout)
    assert tokens(d,'unit.i') == tokens(d,'gcc.i')
    for opt in (0,2):
        run([*ref,'-O'+str(opt),'-fPIE','-MMD','-MT','unit.o','-MF','gcc.d','-c','unit.c','-o',f'gcc{opt}.o'],d)
        assert (d/'gcc.d').read_bytes() == dep
    rows.append(dict(name=name,inputs=list(files),pp='unit.i',object='unit.o'))
    objects[name] = obj

def refuse(name, source, reason=width_error, *, previous=None, prior_reason=width_error, mapped=False, gcc_ok=None):
    body = source.replace(b'@',b'')
    file = 'bad.h' if mapped else 'unit.c'
    files = {'unit.c':b'#include "bad.h"\r\n',file:body.replace(b'\n',b'\r\n')} if mapped else {'unit.c':body}
    d, pp = prepare(name,files)
    now = diagnostic(source,reason,file)
    if previous is not None:
        assert previous.replace(b'@',b'') == body
    was = diagnostic(previous,prior_reason,file) if previous is not None else now
    assert_failure(old,d,was)
    assert_failure(cli,d,now)
    assert not (d/'unit.o').exists() and not (d/'unit.d').exists()
    (d/'unit.o').write_bytes(objects['old-control'])
    (d/'unit.d').write_bytes(hold_dep)
    for tool,err in ((old,was),(cli,now)):
        assert_failure(tool,d,err)
        assert (d/'unit.o').read_bytes() == objects['old-control'] and (d/'unit.d').read_bytes() == hold_dep
        assert not list(d.glob('.cozaic-*.tmp'))
    if gcc_ok is not None:
        run([*ref,'-fsyntax-only','unit.c'],d,0 if gcc_ok else 1)
    rows.append(dict(name=name,inputs=list(files),phase='object',error=now))
    if not mapped:
        assert pp == body and source.index(b'@') < len(pp), (name, pp)
        raw.append(dict(name=name,source=pp.decode(),why=reason,offset=source.index(b'@')))

admit('old-control',control)
admit('word-route',mark(unit,b'j++)',3),options)
admit('edited',mark(unit,b'j++)',3),edited)
admit('pressure',mark(pressure,b'a++,',3))
h=b'unsigned long f(unsigned long start){ unsigned long x=start; '
end=b' return x; }\n'
# These two exact former refusals are now admitted (qword_postfix.py).
admit('for-update',h+b'for(;0;x++@) break;'+end)
admit('for-tail',h+b'for(;0;start=start,x++@) break;'+end)
for name, pattern in (
    ('prefix',b'++x@'),('decrement',b'x--@'),('group-target',b'(x)++@'),
    ('group-value',b'(x++@)'),('binary-value',b'x++ @+ 1UL'),
    ('assign-value',b'start=x++@'),('ternary-value',b'1?x++@:start'),
    ('call-value',b'g(x++@)')
):
    refuse(name,b'void g(unsigned long); '+h+b'for(;0;'+pattern+b') break;'+end,gcc_ok=True)
# The older grammar has no comma value, so it fails before x.
refuse('nested-comma',h+b'for(;0;(start=start@,x++)) break;'+end,'expected )',gcc_ok=True)

for name,src in (
    ('for-test',h+b'for(;x++@;) break;'+end),
    ('for-init',h+b'for(x++@;0;) break;'+end),
    ('formal',b'unsigned long f(unsigned long x){for(;0;x++@) break; return x;}\n'),
    ('signed',b'long f(long y){long x=y; for(;0;x++@) break; return x;}\n'),
    ('wrong-rank',b'unsigned long long f(unsigned long long y){unsigned long long x=y; for(;0;x++@) break; return x;}\n')
):
    refuse(name,src,gcc_ok=True)
bad_lvalue = 'increment needs a writable scalar lvalue'
refuse('readonly-shadow',h+b'{const unsigned long x=1UL;for(;0;x@++) break;}'+end,bad_lvalue,gcc_ok=False,mapped=True)
refuse('pointer',b'unsigned char *f(unsigned char *p){ for(;0;p@++) break; return p; }\n',bad_lvalue,gcc_ok=True)
refuse('body-first',h+b'for(;0;x++) {@absent();}'+end,'unknown function',gcc_ok=False)
refuse('previous-item',h+b'for(;0;@absent(),x++) break;'+end,'unknown function',gcc_ok=False)
refuse('later-item',h+b'for(;0;x++,@absent()) break;'+end,'unknown function',
       previous=h+b'for(;0;x++@,absent()) break;'+end,gcc_ok=False)
for n,tail in (('trailing-comma',b','),('double-comma',b',,start++')):
    src=h+b'for(;0;x++@'+tail+b') break;'+end
    refuse(n,src,bad_update,previous=src,gcc_ok=False)
refuse('lex-first',h+b'for(;0;x++) break; @float y=0;'+end,'C keyword outside the implemented grammar',gcc_ok=True)
refuse('untouched',frontier.marked(words),frontier.reason,previous=mark(words,b'j++)',3),gcc_ok=True)
refuse('untouched-crlf',frontier.marked(words),frontier.reason,previous=mark(words,b'j++)',3),gcc_ok=True,mapped=True)

def instructions(name):
    obj = out/name/'unit.o'
    data, sections, symbols, rel = read_et_rel(obj)
    sec = next(s for s in sections if s['name']=='.text')
    text = section_bytes(data,sec)
    ins = []
    dis = run([root/'usr/bin/objdump','-d','--insn-width=16',obj]).stdout
    for m in re.finditer(rb'^\s*([0-9a-f]+):\s*((?:[0-9a-f]{2} )+)\s*\t(\S+)',dis,re.M):
        at, op = int(m[1],16), bytes.fromhex(m[2].decode())
        assert text[at:at+len(op)] == op
        ins.append((at,op,m[3]))
    return ins,symbols,rel

def verify(dec, fn, homes):
    ins, symbols, rel = dec
    f = next(s for s in symbols if s['name']==fn)
    code = [i for i in ins if f['value']<=i[0]<f['value']+f['size']]
    real = [(i,at,op) for i,(at,op,name) in enumerate(code) if name==b'incq']
    assert len(real)==len(homes), (fn,code)
    for (_,at,op),home in zip(real,homes):
        expected = b'\x48\xff'+(b'\x45'+bytes([home&255]) if home>=-128 else b'\x85'+home.to_bytes(4,'little',signed=True))
        assert op==expected and not any(at<=off<at+len(op) for off,_,_ in rel), (fn,at,op,expected)
    return [dict(at=at,op=op.hex(),home=home) for (_,at,op),home in zip(real,homes)],code,real

real,code,((i,at,op),) = verify(instructions('word-route'),'has_link',(-48,))
off,back,_ = code[i+1]
assert off==at+len(op) and back[:1]==b'\xe9' and off+5+int.from_bytes(back[1:],'little',signed=True)<at
dec = instructions('pressure')
decoded = {'word-route':real, **{name:verify(dec,name,homes)[0] for name,homes in
                                (('update_trace',(-32,-32)),('update128',(-128,)),('update136',(-136,)))}}

driver = here/'qword_for_update_driver.c'
want = b'prefix_ranges=39270 update_traces=27300 home_events=216300 frame_vectors=75\n'
(out/'expected.stdout').write_bytes(want)
(out/'reference-root.txt').write_text(str(root)+'\n')

def linked(name, part, peer, opt, pie, *, args=(), send=False):
    flags = ['-pie'] if pie=='pie' else ['-static','-no-pie']
    run([*ref,*flags,'-Wl,-z,text',f'driver{opt}.o',out/name/part,out/'pressure'/peer,'-o','check'])
    assert int.from_bytes((out/'check').read_bytes()[16:18],'little')==(3 if pie=='pie' else 2)
    r = run([out/'check',*args])
    assert r.stdout==want and not r.stderr, r
    if send:
        links.append(dict(names=[name,'pressure'],parts=[part,peer],driver=opt,pie=pie,status=0,args=list(args)))

for opt in (0,2):
    run([*ref,'-O'+str(opt),'-fPIE','-c',driver,'-o',f'driver{opt}.o'])
    versions = ('unit.o',f'gcc{opt}.o')
    for part,peer,pie in product(versions,versions,('pie','no-pie')):
        linked('word-route',part,peer,opt,pie,send=opt==2 and 'unit.o' in (part,peer))
linked('edited','unit.o','unit.o',2,'pie',args=('edited',),send=True)

narrow = pressure.replace(b', a++, step_seen(4u',b', a=(u64)(unsigned)(a+1UL), step_seen(4u',1)
reorder = pressure.replace(b'step_seen(3u,&a,a), a++,',b'a++, step_seen(3u,&a,a),',1)
mutants = {}
for name,src in (('narrow',narrow),('reorder',reorder),('continue',pressure.replace(b'if(k==skip) continue;',b'if(k==skip) break;',1))):
    assert src!=pressure
    (out/'mutation.c').write_bytes(src)
    run([*ref,'-O2',out/'word-route/unit.c','mutation.c',driver,'-o','bad'])
    bad = subprocess.run([out/'bad'],capture_output=True,timeout=15)
    assert bad.returncode in (62,65) and not bad.stdout and not bad.stderr, (name,bad)
    mutants[name]=bad.returncode
run([*ref,'-O2','-fsanitize=undefined','-fno-sanitize-recover=all','-fsanitize-trap=all',
     out/'word-route/unit.c',out/'pressure/unit.c',driver,'-o','source-trap'])
assert run([out/'source-trap']).stdout==want

d=out/'make'
d.mkdir()
for f,src in {'unit.c':unit.replace(b'@',b''),**options,'trace.o':objects['pressure'],
              'driver.o':(out/'driver2.o').read_bytes()}.items():
    (d/f).write_bytes(src)
(d/'Makefile').write_text('app: unit.o trace.o driver.o\n\t$(GCC) $(LFLAGS) -pie -Wl,-z,text $^ -o $@\n'
     'unit.o: unit.c\n\t$(COZAIC) -MMD -c $<\n-include unit.d\n')
make_run=[make,'-rR','-s','GCC='+str(gcc),'LFLAGS='+' '.join(map(str,ref[1:4])),'COZAIC='+str(cli)]
run([*make_run,'app'],d)
run([*make_run,'-q','app'],d)
assert run([d/'app'],d).stdout==want and (d/'unit.o').read_bytes()==objects['word-route']
for f in ('unit.c','word.h','delta.h','unit.o','unit.d','app','trace.o','driver.o'):
    os.utime(d/f,(1700000000,1700000000))
(d/'delta.h').write_bytes(edited['delta.h'])
os.utime(d/'delta.h',(1700000001,1700000001))
run([*make_run,'-q','app'],d,1)
run([*make_run,'app'],d)
run([*make_run,'-q','app'],d)
assert run([d/'app','edited'],d).stdout==want and (d/'unit.o').read_bytes()==objects['edited']
assert {x for x in ('unit.o','trace.o','driver.o','app') if (d/x).stat().st_mtime_ns!=1700000000*10**9}=={'unit.o','app'}
assert (d/'unit.d').read_bytes()==b'unit.o: unit.c word.h delta.h\n'

report=dict(fixtures=len(rows),rejects=len(rows)-len(objects),wordsOfFirst=frontier.position,
            runtime=want.decode().strip(),decoded=decoded,mutants=mutants,nativeLinks=17,workerLinks=len(links),
            sourceUbTrap=True,selectiveMake=True)
for name,body in (('manifest',rows),('raw',raw),('links',links),('native',report)):
    (out/(name+'.json')).write_text(json.dumps(body,indent=2)+'\n')
print(json.dumps(report))
