#!/usr/bin/env python3
"""File-scope static inline: ordinary linkage, exact ELF and raw output."""
import argparse
import ctypes
import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'baseline', 'baseline-core', 'reference-root', 'results'):
    p.add_argument('--' + option, type=Path, required=True)
a = p.parse_args()
cozaic, old, old_core, root, out = (
    getattr(a, k).resolve() for k in ('compiler', 'baseline', 'baseline_core', 'reference_root', 'results'))
out.mkdir(exist_ok=True, parents=True)
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for key in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS', 'MAKEFILES', 'MFLAGS',
            'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(key, None)
strict = {**env, 'PATH': ''}
host = env.get('CC_LINKER', 'cc')


def run(args, cwd=out, *, status=0, settings=env):
    r = subprocess.run(list(map(str, args)), cwd=cwd, env=settings, capture_output=True, timeout=30)
    assert r.returncode == status, (args, r.returncode, r.stdout, r.stderr)
    return r


gcc = root / 'usr/bin/gcc'
make = root / 'usr/bin/make'
linker = root / 'usr/bin/ld'
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
assert (version, target) == ('16.2.0', 'x86_64-alpine-linux-musl')
assert run([make, '--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors', '-O0', '-fno-inline', '-fkeep-inline-functions']
rows = []


def write(folder, files):
    for k, data in files.items():
        q = folder / k
        q.parent.mkdir(parents=True, exist_ok=True)
        q.write_bytes(data)


def digest(b):
    return hashlib.sha256(b).hexdigest()


def accept(name, src, supplied=None, *, prev=False):
    directory = out / name
    files = {'unit.c': src, **(supplied or {})}
    write(directory, files)
    opts = ['-E', '-P', 'unit.c']
    pp = run([cozaic, *opts], directory, settings=strict).stdout
    assert pp == run([old, *opts], directory, settings=strict).stdout
    (directory / 'unit.i').write_bytes(pp)
    run([cozaic, '-c', 'unit.c', '-MMD'], directory, settings=strict)
    run([*ref, '-c', 'unit.c', '-MMD', '-MF', 'gcc.d', '-MT', 'unit.o', '-o', 'gcc.o'], directory)
    want = ('unit.o: ' + ' '.join(files) + '\n').encode()
    assert want == (directory / 'unit.d').read_bytes() == (directory / 'gcc.d').read_bytes()
    if prev:
        run([old, '-c', 'unit.c', '-o', 'older.o'], directory, settings=strict)
        assert (directory / 'older.o').read_bytes() == (directory / 'unit.o').read_bytes()
    rows.append(dict(name=name, inputs=list(files), pp='unit.i', object='unit.o'))
    return directory


ricebox = here.parents[2]
word = (ricebox / 'toolchain/word.h').read_bytes()
assert digest(word) == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
typedef = word.splitlines(keepends=True)[9]
assert typedef == b'typedef unsigned long u64;\n'
rot = (ricebox / 'you/src/zoxide.c').read_bytes().splitlines(keepends=True)[175]
assert rot == b'static inline u64 rotl(u64 x, int r) { return x << r | x >> (64 - r); }\n'
source_a = typedef + b'''u64 wrap_a(u64 x,int r);
#include "rotate.h"
u64 wrap_a(u64 x,int r){ return rotl(x,r); }
'''
source_b = typedef + b'''static inline u64 rotl(u64 x,int r){ return x+r+17u; }
u64 wrap_b(u64 x,int r){ return rotl(x,r); }
'''
source_mixed = b'''extern int peer(int);
extern int delta;
static inline int down(int n){
    if(n) return n+down(n-1);
    return delta;
}
int call_mixed(int q){
    if(q) return peer(down(q));
    return delta;
}
static inline int unused(void){return 9;}
'''
simple = b'int rotl(void){return 41;} int f(void){return rotl();}\n'
aa = accept('stock', source_a, {'rotate.h': rot})
bb = accept('second-tu', source_b)
mixed = accept('mixed', source_mixed)
only = accept('only-local', b'static inline int alone(void){return 23;}\n')
old_ok = accept('public-reuse', simple, prev=True)
edited_rot = rot.replace(b'return x << r | x >> (64 - r);', b'return (x << r | x >> (64 - r)) ^ 1UL;')
assert rot != edited_rot
edited = accept('edited', source_a, {'rotate.h': edited_rot})


def audit(w, names, first_global, sites=(), references=()):
    raw, sections, symbols, relocs = read_et_rel(w / 'unit.o')
    sym = next(s for s in sections if s['name'] == '.symtab')
    text = next(s for s in sections if s['name'] == '.text')
    rela = next(s for s in sections if s['name'] == '.rela.text')
    assert sym['info'] == first_global and sym['link'] == next(
        s['index'] for s in sections if s['name'] == '.strtab')
    assert rela['info'] == text['index'] and rela['link'] == sym['index']
    assert len(symbols) == 2 + len(names) and symbols[0]['name'] == '' and symbols[1]['type'] == 3
    assert [x['name'] for x in symbols[2:]] == list(names)
    assert all(x['bind'] == int(i >= first_global) for i, x in enumerate(symbols))
    by_name = {x['name']: x for x in symbols}
    for local in symbols[2:first_global]:
        assert local['section'] == text['index'] and local['type'] == 2
        assert local['size'] and local['value']+local['size'] <= text['size']
    assert [(symbols[info >> 32]['name'], info & 0xffffffff, addend) for _,info,addend in relocs] == list(references)
    code = section_bytes(raw, text)
    ops = decode_text(w / 'unit.o', code)
    offsets = []
    for caller, callee in sites:
        f,g = by_name[caller],by_name[callee]
        matches = [at for at,(n,asm) in ops.items() if includes(f,at,n) and code[at] == 0xe8 and n == 5
                   and at+1 not in {p for p,_,_ in relocs}]
        assert len(matches) == 1, (caller, callee, matches)
        at = matches[0]
        disp, = struct.unpack_from('<i', code, at+1)
        assert at + 5 + disp == g['value'] and disp != 0
        offsets.append(dict(caller=caller,callee=callee,at=at,disp=disp,target=g['value']))
    return by_name, offsets


sa, a_sites = audit(aa, ('rotl','wrap_a'), 3, [('wrap_a','rotl')])
sb, b_sites = audit(bb, ('rotl','wrap_b'), 3, [('wrap_b','rotl')])
sm, mixed_sites = audit(mixed, ('down','unused','peer','call_mixed','delta'), 4,
                        [('down','down'),('call_mixed','down')], [('delta',9,-4),('peer',4,-4),('delta',9,-4)])
assert sa['wrap_a']['value'] == 0 < sa['rotl']['value'] and a_sites[0]['disp'] > 0
assert sb['rotl']['value'] == sm['down']['value'] == 0 and b_sites[0]['disp'] < 0
assert sm['peer']['section'] == sm['delta']['section'] == 0
audit(only, ('alone',), 3)
audit(old_ok, ('rotl','f'), 2, references=[('rotl',4,-4)])
audit(edited, ('rotl','wrap_a'), 3, [('wrap_a','rotl')])

# Each oracle below is compiled by the separate pinned GCC.
rot_driver = typedef + b'''
u64 wrap_a(u64,int),wrap_b(u64,int);
#ifdef HAS_OVERRIDE
u64 rotl(u64,int);
#endif
static u64 by_bit(u64 x,int r){
    u64 v=0;
    for(int i=0;i<64;++i)v|=((x>>i)&1UL)<<((i+r)&63);
    return v;
}
int main(int argc,char**argv){
    (void)argv;
    u64 x=0x9100a274cb038512UL;
    for(int r=1;r<64;++r){
        if(wrap_a(x,r)!=(by_bit(x,r)^(argc>1))||
           wrap_a(~x,r)!=(by_bit(~x,r)^(argc>1)))return r;
        if(wrap_b(x,r)!=x+r+17u)return r+64;
    }
#ifdef HAS_OVERRIDE
    if(rotl(5,1)!=99UL)return 200;
#endif
    return 0;
}
'''
write(out, {
    'rot-driver.c':rot_driver,
    'override.c':typedef+b'u64 rotl(u64 x,int r){return x+r+93u;}\n',
    'outside.c':typedef+b'u64 rotl(u64,int);int main(void){return rotl(5,1)!=99UL;}\n',
    'mixed-driver.c':b'''int call_mixed(int); int delta=13;
int peer(int x){return x*2;}
int main(void){return call_mixed(5)!=56 || call_mixed(2)!=32 || call_mixed(0)!=13;}
''',
})
for stem in ('rot-driver','override','outside','mixed-driver'):
    run([*ref,'-c',stem+'.c'])
run([*ref,'-DHAS_OVERRIDE','-c','rot-driver.c','-o','rot-override-driver.o'])
orders = 0
for p1,p2 in itertools.product(('unit.o','gcc.o'), repeat=2):
    for pair in ((aa/p1,bb/p2),(bb/p2,aa/p1)):
        run([host, 'rot-driver.o', *pair, '-o','rot-app'])
        run(['./rot-app'])
        orders += 1
run([host,'rot-override-driver.o',aa/'unit.o',bb/'unit.o','override.o','-o','all-three'])
run(['./all-three'])
outside = run([host, 'outside.o', aa/'unit.o', bb/'unit.o', '-o','not-exported'], status=1)
assert b'undefined reference' in outside.stderr and b'rotl' in outside.stderr
run([host, 'outside.o', aa/'unit.o', bb/'unit.o', 'override.o','-o','provided'])
run(['./provided'])
assert b'rotl' not in run(['nm','-g',aa/'unit.o',bb/'unit.o']).stdout
run([linker,'-r',aa/'unit.o',bb/'unit.o','-o','joined.o'])
joined = run(['readelf','-W','-s','-r','joined.o']).stdout
joined_locals = [x.split() for x in joined.splitlines() if x.endswith(b' rotl')]
assert len(joined_locals)==2 and all(x[3:5]==[b'FUNC',b'LOCAL'] for x in joined_locals)
assert b'There are no relocations in this file.' in joined
run([host,'rot-driver.o','joined.o','-o','joined'])
run(['./joined'])
for candidate in ('unit.o','gcc.o'):
    run([host,'mixed-driver.o',mixed/candidate,'-o','mixed-app'])
    run(['./mixed-app'])
    run([host,'rot-driver.o',edited/candidate,bb/'unit.o','-o','edited-app'])
    run(['./edited-app','edited'])

with tempfile.TemporaryDirectory(prefix='cozaic-static-inline-make-') as tmp:
    w = Path(tmp)
    write(w, {'unit.c':source_a,'rotate.h':rot,'second.c':source_b,'driver.c':rot_driver})
    (w/'Makefile').write_text('''app: unit.o second.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -c -MMD $<
second.o: second.c
	$(COZAIC) -c -MMD $<
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d second.d
''')
    for f in w.iterdir():
        os.utime(f,(1700000000,1700000000))
    args = [make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
            'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    run(args,w);run(['./app'],w);run([*args,'-q'],w)
    assert (w/'unit.o').read_bytes()==(aa/'unit.o').read_bytes()
    deps = (w/'unit.d').read_bytes()
    outputs = ('app','unit.o','second.o','driver.o')
    for f in outputs:os.utime(w/f,(1700000001,1700000001))
    (w/'rotate.h').write_bytes(edited_rot);os.utime(w/'rotate.h',(1700000002,1700000002))
    run([*args,'-q'],w,status=1)
    run(args,w);run(['./app','edited'],w);run([*args,'-q'],w)
    assert {f for f in outputs if (w/f).stat().st_mtime_ns!=1700000001*10**9}=={'app','unit.o'}
    assert (w/'unit.d').read_bytes()==deps
    assert (w/'unit.o').read_bytes()==(edited/'unit.o').read_bytes()

# Typed and locality rejections are subset boundaries, not claims that
# every wider C declaration is invalid. Only GCC-accepted controls are run.
scope = 'only file-scope static inline function definitions are supported'
redecl = 'redeclaration of a static inline function is outside subset'
function_def = 'static inline requires a function definition'
checks = [
    # static_definitions.py replays the retired plain-static case
    # against the exact old compiler and checks the same input now.
    ('bare-inline','@inline int f(void){return 1;}',scope,0),
    ('extern-inline','extern @inline int f(void){return 1;}',scope,0),
    ('reordered','@inline static int f(void){return 1;}',scope,0),
    ('data','static inline int @d=1;',function_def,1),
    ('prototype','static inline int f(void)@;',function_def,0),
    ('main-local','static inline int @main(void){return 0;}','static inline main is outside subset',None),
    ('outer-const','static inline @const int f(void){return 0;}',scope,0),
    ('block-static','int f(void){@static int v=1;return v;}','unsupported or missing expression',0),
    ('pair-return','struct P{int a,b;}; static inline @struct P f(struct P x){return x;}',
     'static inline functions require a scalar or void return',0),
    ('pair-argument','struct P{int a,b;}; static inline int f(@struct P x){return x.a;}',
     'static inline functions require scalar parameters',0),
    ('earlier-use','int f(void){return @nearby();}\nstatic inline int nearby(void){return 1;}',
     'static inline function is not yet visible',1),
    ('same-name','static inline int f(void){return 1;} static inline int @f(void){return 2;}',redecl,1),
    ('prior-public','int f(void); static inline int @f(void){return 1;}',redecl,1),
    ('later-extern','static inline int f(void){return 1;} extern int @f(void);',redecl,0),
    ('later-ordinary','static inline int f(void){return 1;} int @f(void);',redecl,0),
    ('typedef-collision','typedef int f; static inline int @f(void){return 1;}',
     'invalid or conflicting function declaration',1),
    ('parameter-arity','static inline int n(int x){return x;} int f(void){return @n();}',
     'wrong number of call arguments',1),
    ('never-declared','int f(void){return @rotl();}','unknown function',1),
    ('late-body','static inline int l(void){return 1;}\nint f(void){return l();}\nint z(void){return 1+@;}',
     'unsupported or missing expression',1),
]
keep = (aa/'unit.o').read_bytes()
for name, marked, reason, gcc_status in checks:
    index = marked.index('@')
    column = index-marked.rfind('\n',0,index)
    line = 2+marked[:index].count('\n')
    src = ('// physical prefix\r\n'+marked.replace('@','').replace('\n','\r\n')+'\r\n').encode()
    w = out/name
    write(w,{'unit.c':src,'unit.o':keep,'unit.d':b'held dependencies\n'})
    r = run([cozaic,'-c','unit.c','-MMD'],w,status=1,settings=strict)
    assert r.stderr==f'unit.c:{line}:{column}: error: {reason}\n'.encode() and not r.stdout,(name,r.stderr)
    assert (w/'unit.o').read_bytes()==keep and (w/'unit.d').read_bytes()==b'held dependencies\n'
    assert not list(w.glob('.cozaic-*.tmp'))
    if gcc_status is not None:
        run([*ref,'-fsyntax-only','unit.c'],w,status=gcc_status)
    rows.append(dict(name=name,inputs=['unit.c'],phase='object',
                     error=dict(file='unit.c',line=line,column=column,reason=reason)))

# Model the ordinary dense call case and a different late output-cap
# case without a second compiler path. The surviving direct object
# uses only one outgoing data record per call/store.
cap = 512*1024
head = b'int g=0;\nstatic inline int l(void){return 1;}\nint f(void){\n'
tail = b'return 0;}\n'
large = accept('dense-direct', head + b'g=l();'*7600 + b'\n'+tail)
raw, secs, syms, refs = read_et_rel(large/'unit.o')
assert len(raw)==365696 and len(refs)==7600
code = section_bytes(raw,next(s for s in secs if s['name']=='.text'))
assert len(code)==182440 and syms[2]['name']=='l' and syms[2]['value']==0
for i,(address,info,addend) in enumerate(refs):
    start = 31+24*i
    assert (address,info,addend)==(start+3,(4<<32)|9,-4)
    assert code[start+12]==0xe8 and struct.unpack_from('<i',code,start+13)[0]==-(start+17)
write(out,{'dense-driver.c':b'int f(void); extern int g; int main(void){return f()!=0 || g!=1;}\n'})
run([*ref,'-c','dense-driver.c'])
for o in ('unit.o','gcc.o'):
    run([host,'dense-driver.o',large/o,'-o','dense-app'])
    run(['./dense-app'])

# Independent x86/ELF prefix for g=g; * 8000 then g=l(). Its relocation
# stream fills raw output before the section table. Outgoing g stays 4.
frame = bytes.fromhex('55 48 89 e5 48 81 ec 00 00 00 00')
leave = bytes.fromhex('c9 c3 0f 0b')
address = bytes.fromhex('48 8b 15 00 00 00 00')
assign = address+bytes.fromhex('52')+address+bytes.fromhex('8b 02 5a 89 02')
helper = frame+bytes.fromhex('b8 01 00 00 00')+leave
rep = len(helper)+len(frame)
call_at = rep+len(assign)*8000
as_call = address+bytes.fromhex('52 48 83 ec 08 e8') + struct.pack('<i',-(call_at+17)) + bytes.fromhex('48 83 c4 08 5a 89 02')
text = helper+frame+assign*8000+as_call+bytes.fromhex('b8 00 00 00 00')+leave
assert len(text)==160064
ident = b'\x7fELF\x02\x01\x01'+bytes(9)
expected = struct.pack('<16sHHIQQQIHHHHHH',ident,1,62,1,0,0,0,0,64,0,0,64,9,8) + text + bytes(8)
records = [rep+20*i+k for i in range(8000) for k in (3,11)]+[call_at+3]
expected += b''.join(struct.pack('<QQq',word,(4<<32)|9,-4) for word in records)
assert len(expected)>cap
expected = expected[:cap]
late = head+b'g=g;'*8000+b'g=l();\n'+tail
old_late = b'int g=0; int f(void){\n'+b'g=g;'*8000+b'\n'+tail
early = (out/'late-body/unit.c').read_bytes()
rawa = (aa/'unit.i').read_bytes()


class Core:
    def __init__(self, file):
        checks = ['-fsanitize=undefined','-fno-sanitize-recover=all'] if env.get('STATIC_INLINE_RAW_UBSAN') else []
        run([host,'-std=c11','-O2','-fPIC','-shared',*checks,file,'-o',out/(file.parent.name+'-raw.so')])
        c = ctypes.CDLL(str(out/(file.parent.name+'-raw.so')))
        # The copied source directories select distinct DSO names, so
        # the dynamic loader cannot reuse the predecessor's handle.
        for s in ('compiler_input','compiler_output','compiler_error'):
            getattr(c,s).restype=ctypes.c_void_p
        c.compiler_run.argtypes=(ctypes.c_uint,)
        c.compiler_run.restype=ctypes.c_uint
        c.compiler_error_at.restype=ctypes.c_uint
        self.c = c
        self.b = c.compiler_input()
        self.o = c.compiler_output()

    def call(self, src):
        ctypes.memmove(self.b,src,len(src))
        n=self.c.compiler_run(len(src))
        assert (self.b,self.o)==(self.c.compiler_input(),self.c.compiler_output())
        if n:
            return n,None,None
        return n,ctypes.string_at(self.c.compiler_error()).decode(),self.c.compiler_error_at()

    def output(self,n=cap):
        return ctypes.string_at(self.o,n)


# Build the actual current and previous raw cores into distinct modules.
candidate_core = here.parents[1]/'src/compiler.c'
with tempfile.TemporaryDirectory(prefix='cozaic-static-inline-raw-') as tmp:
    d=Path(tmp)
    # Include paths and full source come from the original cores.
    def open_core(source,label):
        q=d/label
        q.mkdir()
        for n in ('compiler.c','compiler.h','character.h','pp_lex.h'):
            (q/n).write_bytes((source.parent/n).read_bytes())
        return Core(q/'compiler.c')
    # Distinct names for the dynamic loader are set by source directory.
    before=open_core(old_core,'before')
    after=open_core(candidate_core,'after')
    n,err,at=after.call(rawa)
    assert (n,err,at)==(len(keep),None,None)
    old_window=after.output()
    assert old_window[:n]==keep
    n,err,at=after.call(early)
    assert (n,err,at)==(0,'unsupported or missing expression',early.index(b'+;')+1)
    assert after.output()==old_window
    public=(old_ok/'unit.o').read_bytes()
    assert before.call(simple)==after.call(simple)==(len(public),None,None)
    assert before.output(len(public))==after.output(len(public))==public
    assert before.call(old_late)==after.call(old_late)==(0,'module exceeds output capacity',0)
    old_prefix=before.output()
    assert old_prefix==after.output()
    assert after.call(late)==(0,'module exceeds output capacity',0)
    assert after.output()==expected
    assert after.call(rawa)==(len(keep),None,None) and after.output(len(keep))==keep
    assert after.call((large/'unit.i').read_bytes())==(len(raw),None,None) and after.output(len(raw))==raw

write(out,{
    'raw-valid.c':rawa,'raw-early.c':early,'raw-old-cap.c':old_late,'raw-local-cap.c':late,'raw-reset.c':simple,
    'raw-old-cap.bin':old_prefix,'raw-local-cap.bin':expected,
})
(out/'manifest.json').write_text(json.dumps(rows,indent=2)+'\n')
receipt=dict(fixtures=len(rows),oracleGCC=version,make='4.4.1',mixedLinkOrders=orders,
             directCalls=a_sites+b_sites+mixed_sites,denseBytes=len(raw),externalRows=len(refs),
             savedLocalRelaRows=7600,rawOldPrefix=digest(old_prefix),rawLocalPrefix=digest(expected),
             authenticRotate=digest(rot),oldObjectOwned=True)
(out/'native.json').write_text(json.dumps(receipt,indent=2)+'\n')
print(json.dumps(receipt))
