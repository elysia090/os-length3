#!/usr/bin/env python3
"""Linear closed-group expansion from pristine ioctl.h, with pinned C17 parity."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

p=argparse.ArgumentParser(description=__doc__)
for k in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+k,type=Path,required=True)
a=p.parse_args()
cc,old,root,out=(getattr(a,k).resolve() for k in ('compiler','baseline','reference_root','results'))
out.mkdir()
env={k:v for k,v in os.environ.items() if k not in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT',
     'SUNPRO_DEPENDENCIES','MAKEFLAGS','MAKEFILES','MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES')}
env.update(LC_ALL='C',SOURCE_DATE_EPOCH='1700000000')
empty={**env,'PATH':''}
gcc,make=root/'usr/bin/gcc',root/'usr/bin/make'
triplet='x86_64-alpine-linux-musl'
ref=[gcc,'--sysroot='+str(root),f'-B{root}/usr/libexec/gcc/{triplet}/16.2.0/',
     f'-B{root}/usr/bin/','-std=c17','-pedantic-errors']
pp=['-E','-P','unit.c']
obj=['-c','-MMD','unit.c']
inc=['-I','inc']
quotes=b'#define RAW(x) #x\n#define FWD(x) RAW(x)\n'
base=b'#include <asm-generic/ioctl.h>\n'
header='inc/asm-generic/ioctl.h'
cycle=b'recursive grouped macro expansion is unsupported'
fanout=b'grouped macro expansion requires at most one compound occurrence'
leaf=b'grouped macro name must resolve to one integer token or an ordinary unbound identifier'
makefile=b'''check: unit.o driver.o
	$(REF) -static -no-pie -Wl,-z,text -o $@ $^
unit.o: unit.c
	$(COZAIC) -I inc -c -MMD $<
driver.o: driver.c
	$(REF) -c $< -o $@
-include unit.d
'''
pins={
 'linux/pmu.h':'3b8cc30fb9a133d9b258db744c3959a48b126d2c631fc1b39dce9ea6d8815bc1',
 'linux/ioctl.h':'ba73b5892de6605e6c40b151820e367dfcb98cbdb3f8f468c5ef2bd8437df873',
 'asm/ioctl.h':'9c6ca9e365296a6b66747cbebdcf76972b8cce7aab91e55bf4ab1f3581df9c2a',
 'asm-generic/ioctl.h':'c61365a9b4282a9ac583ce3d417e09e8dfce75458b64d45179640c82eafa7eed',
}
def run(cmd,w,status=0,*,cozaic=False):
    r=subprocess.run(list(map(str,cmd)),cwd=w,env=empty if cozaic else env,
                     capture_output=True,timeout=20)
    assert r.returncode==status,(cmd,r.returncode,r.stdout[:300],r.stderr)
    return r

def cli(tool,w,flags=pp,status=0):
    r=run([tool,*flags],w,status,cozaic=True)
    assert not (r.stderr if status==0 else r.stdout)
    return r

def lines(text):
    # Native retains Linux header comments; witness strings contain no
    # comment delimiters. Every other nonempty line still must match.
    t=re.sub(rb'/\*.*?\*/|//[^\r\n]*',b' ',text,flags=re.S)
    return [ln.strip() for ln in t.splitlines() if ln.strip()]

def stamp(f):
    s=f.stat()
    return f.read_bytes(),s.st_ino,s.st_mtime_ns,s.st_ctime_ns

def chain(depth,doubling=False):
    return b'#define N 7\n#define G0 (N)\n'+b''.join(
        (f'#define G{i} (G{i-1}'+(f'+G{i-1}' if doubling else '')+')\n').encode()
        for i in range(1,depth))

assert run([gcc,'-dumpmachine'],out).stdout==triplet.encode()+b'\n'
assert run([gcc,'-dumpfullversion'],out).stdout==b'16.2.0\n'
assert run([make,'--version'],out).stdout.startswith(b'GNU Make 4.4.1\n')
want_driver=b'int value(void); int main(int argc,char **argv){(void)argv;return value()!=(argc==2?15:16);}\n'
real_expected=[b'"IOCSIZE_SHIFT"',b'"(((0+8)+8))"',b'"(((0+7)+8))"']
real=(base+quotes+b'#if IOCSIZE_SHIFT != 16\n#error base\n#endif\nRAW(IOCSIZE_SHIFT)\nFWD(IOCSIZE_SHIFT)\n'
      b'#undef _IOC_NRBITS\n#define _IOC_NRBITS WIDTH\n#define WIDTH 7\n#if IOCSIZE_SHIFT != 15\n'
      b'#error rebound\n#endif\nFWD(IOCSIZE_SHIFT)\n')
source=base+b'int value(void){return IOCSIZE_SHIFT;}\n'
reports=[]
for ending,nl in [('lf',b'\n'),('crlf',b'\r\n')]:
    with tempfile.TemporaryDirectory(prefix='group-chain-') as tmp:
        w=Path(tmp)
        unit=w/'unit.c'
        def phys(x):return x.replace(b'\n',nl)
        def write(x):unit.write_bytes(phys(x))
        for h,digest in pins.items():
            raw=(root/'usr/include'/h).read_bytes()
            assert sha256(raw).hexdigest()==digest
            f=w/'inc'/h
            f.parent.mkdir(parents=True,exist_ok=True)
            f.write_bytes(phys(raw))
        write(b'#include <linux/pmu.h>\nint value(void){return IOCSIZE_SHIFT;}\n')
        before=b'inc/asm-generic/ioctl.h:103:23: error: grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement\n'
        for flags in (pp,obj):
            assert cli(old,w,[*inc,*flags],1).stderr==before
        res=cli(cc,w,[*inc,*pp])
        assert b'int value(void){return (((0+8)+8));}' in res.stdout, res.stdout[-120:]
        cli(cc,w,[*inc,*obj])
        assert (w/'unit.d').read_bytes()==b'unit.o: unit.c '+b' '.join(b'inc/'+h.encode() for h in pins)+b'\n'
        write(real)
        assert lines(cli(cc,w,[*inc,*pp]).stdout)==lines(run([*ref,*inc,*pp],w).stdout)==real_expected

        write(source)
        init=cli(cc,w,[*inc,*obj])
        assert not init.stdout
        held=(w/'unit.o').read_bytes()
        deps=b'unit.o: unit.c inc/asm-generic/ioctl.h\n'
        assert (w/'unit.d').read_bytes()==deps
        (w/'flat.c').write_bytes(run([*ref,*inc,*pp],w).stdout)
        cli(old,w,['-c','flat.c'])
        assert (w/'flat.o').read_bytes()==held
        (w/'driver.c').write_bytes(want_driver)
        (w/'Makefile').write_bytes(makefile)
        (w/'unit.o').unlink()
        (w/'unit.d').unlink()
        h=w/header
        for f in (unit,h,w/'driver.c'):os.utime(f,(1699999999,1699999999))
        mk=[make,'-rR','--no-print-directory','check','REF='+shlex.join(list(map(str,ref))),
            'COZAIC='+shlex.quote(str(cc))]
        run(mk,w); run([w/'check'],w); run([*mk,'-q'],w)
        outputs=[w/f for f in ('check','unit.o','driver.o')]
        prior=1700000000000000000
        for f in outputs:os.utime(f,(1700000000,1700000000))
        raw=h.read_bytes()
        revised,replacements=re.subn(rb'(?m)^(#define _IOC_NRBITS[ \t]+)8(\r?)$',rb'\g<1>7\g<2>',raw,count=1)
        assert replacements==1
        h.write_bytes(revised); os.utime(h,(1700000001,1700000001))
        run([*mk,'-q'],w,1); run(mk,w)
        assert {f.name for f in outputs if f.stat().st_mtime_ns!=prior}=={'check','unit.o'}
        run([w/'check','edited'],w); run([*mk,'-q'],w)
        assert (w/'unit.d').read_bytes()==deps
        paths=[w/'unit.o',w/'unit.d']
        kept=[stamp(f) for f in paths]

        good=(
         (b'#define B (1)\n#define A (B)\n#define F(x) 99\n#define I(x) x\nF A\nI(F A)\n',[b'F ((1))',b'99']),
         (b'#define DROP 0\n#define N 3\n#define CHILD ( N )\n#define ROOT ( CHILD )\n#undef DROP\n'
          b'#undef N\n#define N 7\n#define MOVED ( ROOT )\n'+quotes+b'#if MOVED + MOVED == 14\nFWD(MOVED)\n#endif\n',
          [b'"( ( ( 7 ) ) )"']),
         (b'#define A ( N )\n#define A ( \t N  )\n'+quotes+b'FWD(A)\n',[b'"( N )"']),
         (b'#define T (1U >> 64U)\n#define G (T)\n#if (0 ? G : -1) < 0\nbad\n#else\nok\n#endif\n',[b'ok']),
         (b'#define T (1 >> 64U)\n#define G (T)\n#if (0 ? G : -1) < 0\nok\n#else\nbad\n#endif\n',[b'ok']),
         (b'#define B (7)\n#define A (B)\n#if 1 || (A / 0)\nok\n#endif\n',[b'ok']),
         (b'#define G (G)\n#ifdef G\nexists\n#endif\n',[b'exists']),
         (chain(64)+b'#if G63 == 7\nok\n#endif\n',[b'ok']),
        )
        for x,expected in good:
            write(x)
            assert lines(cli(cc,w).stdout)==lines(run([*ref,*pp],w).stdout)==expected

        refused=(
         ('self',b'#define G (G)\nG\n',b'unit.c:2:1: error: '+cycle),
         ('two-node',b'#define A (B)\n#define B (A)\nA\n',b'unit.c:3:1: error: '+cycle),
         ('alias-reentry',b'#define A B\n#define B (A)\nA\n',b'unit.c:3:1: error: '+cycle),
         ('dead-cycle',b'#define A (B)\n#define B (A)\n#if 0 && A\n#endif\n',b'unit.c:3:10: error: '+cycle),
         ('second-compact',b'#define T (7)\n#define G (T+T)\nG\n',b'unit.c:3:1: error: '+fanout),
         ('doubling',chain(60,True)+b'#if G59\nbad\n#endif\n',b'unit.c:62:5: error: '+fanout),
         ('beyond-depth',chain(65)+b'G64\n',b'unit.c:67:1: error: grouped macro expansion nesting exceeds 64'),
         ('active-divide',b'#define B (7)\n#define A (B)\n#if 0 & (A / 0)\nbad\n#endif\n',
          b'unit.c:3:12: error: division by zero in preprocessing condition'),
         ('bare-function',b'#define A (F)\n#define F(x) 99\nA\n',b'unit.c:3:1: error: '+leaf),
         ('quoted-group',b'#define A (M)\n#define N "a"\n#define M N "b"\nA\n',b'unit.c:4:1: error: '+leaf),
         ('reserved',b'#define A (__UNKNOWN)\nA\n',b'unit.c:2:1: error: '+leaf),
         ('gap-redefine',b'#define A (N)\n#define A ( N )\nA\n',b'unit.c:2:9: error: conflicting macro definition'),
        )
        for name,x,expected in refused:
            write(x)
            for flags in (pp,obj):
                assert cli(cc,w,flags,1).stderr==expected+b'\n',name
                assert [stamp(f) for f in paths]==kept
        write(source)
        assert not cli(cc,w,[*inc,*obj]).stdout
        assert [f.read_bytes() for f in paths]==[x[0] for x in kept]
        reports.append(dict(ending=ending,base=sha256(held).hexdigest(),edited=sha256(kept[0][0]).hexdigest(),
                            edited_value=[16,15],values=real_expected[-1].decode(),
                            defined_controls=len(good),refusals=[n for n,_,_ in refused]))
(out/'manifest.json').write_text(json.dumps(dict(pins=pins,rows=reports),indent=2)+'\n')
print('PASS pristine ioctl values/gaps, mixed GCC ELF, two selective Make builds, 16 defined and 24 refusal/retention probes.')
