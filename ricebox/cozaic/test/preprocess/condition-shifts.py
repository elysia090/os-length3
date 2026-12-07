#!/usr/bin/env python3
"""Pinned C17 shift masks, borrowed expansion, and exact publication guards."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
for key in ('compiler', 'baseline', 'reference-root', 'results'):
    p.add_argument('--'+key, type=Path, required=True)
a = p.parse_args()
cc, old, root, out = (getattr(a, k).resolve()
                      for k in ('compiler','baseline','reference_root','results'))
out.mkdir()
env = {k: v for k, v in os.environ.items() if k not in (
    'CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','SUNPRO_DEPENDENCIES',
    'MAKEFLAGS','MAKEFILES','MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH': ''}
gcc, make = (root/'usr/bin'/k for k in ('gcc','make'))
triplet = 'x86_64-alpine-linux-musl'
ref = [gcc,'--sysroot='+str(root),f'-B{root}/usr/libexec/gcc/{triplet}/16.2.0/',
       f'-B{root}/usr/bin/','-std=c17','-pedantic-errors']
pp, obj = ['-E','-P','unit.c'], ['-c','-MMD','unit.c']
group_error = b'grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement'
count_error = b'conditional shift count is outside 0..63'
overflow = b'signed integer overflow in preprocessing condition'
token_error = b'unsupported conditional expression token'

def run(cmd, wd, status=0, cozaic=False):
    r = subprocess.run(list(map(str,cmd)), cwd=wd, env=strict if cozaic else env,
                       timeout=20, capture_output=True)
    assert r.returncode == status and (status == 0 or not r.stdout), (cmd,r.returncode,r.stdout[:300],r.stderr)
    return r

def source(where, name, data):
    f=where/name
    f.parent.mkdir(exist_ok=True,parents=True)
    f.write_bytes(data)

def cpp(tool, wd, flags=pp, status=0):
    return run([tool,*flags],wd,status,cozaic=True)

def stamp(f):
    s=f.stat()
    return f.read_bytes(),s.st_ino,s.st_mtime_ns,s.st_ctime_ns

def diagnostic(text, at, reason):
    return b'unit.c:%d:%d: error: %s\n' % (1+text[:at].count(b'\n'),
                                         at-text.rfind(b'\n',0,at),reason)

def no_header_comments(text):
    # The witness's only strings contain digits, names, punctuation and
    # spaces; comment delimiters cannot occur inside those strings.
    return re.sub(rb'/\*.*?\*/|//[^\r\n]*',b' ',text,flags=re.S)

def mask_tokens(text):
    # This consumer emits only identifiers, integers and these punctuators.
    text=no_header_comments(text)
    atom=rb'[a-zA-Z_][a-zA-Z_0-9]*|[0-9][a-zA-Z_0-9]*|<<|==|[-(){};,=]'
    assert not re.sub(atom,b'',text).strip(),text
    return re.findall(atom,text)

def numeric(n):
    if n == -(1<<63):return '(-9223372036854775807LL-1)'
    if n < 0:return '('+str(n)+'LL)'
    return str(n)+'LL'

assert run([gcc,'-dumpfullversion'],out).stdout==b'16.2.0\n'
assert run([gcc,'-dumpmachine'],out).stdout==triplet.encode()+b'\n'
assert run([make,'--version'],out).stdout.startswith(b'GNU Make 4.4.1\n')

checks=[]
high=1<<63
for k in range(64):
    top=(high-1)>>k
    # Every legal count; edges are computed independently as Python
    # integers, not by reproducing the candidate's signed bit trick.
    checks.extend((
        f'(({top}LL << {k}U) == {top*(1<<k)}LL)',
        f'((0LL << {k}) == 0)',
        f'((0xffffffffffffffffULL << {k}) == {(2*high-1)*(1<<k)%(2*high)}ULL)',
        f'(({numeric(-high)} >> {k}U) == {numeric(-high//(1<<k))})',
        f'(((-3LL) >> {k}) == {numeric(-3//(1<<k))})',
        f'((0xffffffffffffffffULL >> {k}) == {(2*high-1)//(1<<k)}ULL)',
    ))
checks.extend((
    '((1 << 1U) - 3 < 0)', '((0 ? (1 << 64U) : -1) < 0)',
    '(!((0 ? (1U << -1) : -1) < 0))', '(!(0 && (1 << -1)))',
    '(1 || (1 >> 64U))', '(8 >> 1 >> 1) == 2',
    '(1 + 2 << 1) == 6', '(1 << 2 < 2) == 0',
    '((1 /* retains token boundary */ << 3) == 8)',
    '((1 << '+chr(92)+'\n  4) == 16)',
))
matrix=b''.join(f'#if {e}\nok\n#else\nbad\n#endif\n'.encode() for e in checks)
pins={
    'linux/pmu.h':'3b8cc30fb9a133d9b258db744c3959a48b126d2c631fc1b39dce9ea6d8815bc1',
    'linux/ioctl.h':'ba73b5892de6605e6c40b151820e367dfcb98cbdb3f8f468c5ef2bd8437df873',
    'asm/ioctl.h':'9c6ca9e365296a6b66747cbebdcf76972b8cce7aab91e55bf4ab1f3581df9c2a',
    'asm-generic/ioctl.h':'c61365a9b4282a9ac583ce3d417e09e8dfce75458b64d45179640c82eafa7eed',
}
pre=b'inc/asm-generic/ioctl.h:39:21: error: '+group_error+b'\n'
incdir=['-I','inc']
masks=b'''int masks(int i){
    if(i==0)return _IOC_NRMASK;
    if(i==1)return _IOC_TYPEMASK;
    if(i==2)return _IOC_SIZEMASK;
    return _IOC_DIRMASK;
}
'''
pred=b'''#if _IOC_NRMASK != 255 || _IOC_TYPEMASK != 255 || _IOC_SIZEMASK != 16383 || _IOC_DIRMASK != 3
#error unexpected mask
#endif
'''
driver=b'''int masks(int);
int main(int argc,char **argv){
    (void)argv;
    return masks(0)!=(argc==2?127:255) || masks(1)!=255 || masks(2)!=16383 || masks(3)!=3;
}
'''
name='asm-generic/ioctl.h'
raw=(root/'usr/include'/name).read_bytes()
assert sha256(raw).hexdigest()==pins[name]
unrelated=b'#define IOCSIZE_SHIFT\t(_IOC_SIZESHIFT)\n'
assert raw.count(unrelated)==1
bounded=raw.replace(unrelated,b'\n')  # change only the documented next blocker
makefile=b'''check: unit.o driver.o
	$(REF) -static -no-pie -Wl,-z,text -o $@ $^
unit.o: unit.c
	$(COZAIC) -I inc -c -MMD $<
driver.o: driver.c
	$(REF) -c $< -o $@
-include unit.d
'''

accepted=[]
refused=[]
for label,nl in [('lf',b'\n'),('crlf',b'\r\n')]:
    with tempfile.TemporaryDirectory(prefix='shifts-'+label+'-') as td:
        w=Path(td)
        phys=lambda b:b.replace(b'\n',nl)
        source(w,'unit.c',phys(matrix))
        assert cpp(cc,w).stdout.split()==run([*ref,*pp],w).stdout.split()==[b'ok']*len(checks)
        assert token_error in cpp(old,w,status=1).stderr

        for path, expected in pins.items():
            b=(root/'usr/include'/path).read_bytes()
            assert sha256(b).hexdigest()==expected
            source(w,'inc/'+path,phys(b))
        source(w,'unit.c',phys(b'#include <linux/pmu.h>\n'+pred+masks))
        for opts in (pp,obj):
            assert cpp(old,w,[*incdir,*opts],1).stderr==pre
        full=cpp(cc,w,[*incdir,*pp]).stdout
        assert mask_tokens(full)==mask_tokens(run([*ref,*incdir,*pp],w).stdout)
        cpp(cc,w,[*incdir,*obj])
        assert (w/'unit.d').read_bytes()==b'unit.o: unit.c '+b' '.join(b'inc/'+h.encode() for h in pins)+b'\n'
        source(w,'driver.c',driver)
        run([*ref,*incdir,'-static','-no-pie','-Wl,-z,text','unit.c','driver.c','-o','ref-only'],w)
        run([w/'ref-only'],w)
        run([*ref,'-static','-no-pie','-Wl,-z,text','unit.o','driver.c','-o','cozaic-mixed'],w)
        run([w/'cozaic-mixed'],w)

        header=w/'inc'/name
        source(w,'inc/'+name,phys(bounded))
        source(w,'unit.c',phys(b'#include <'+name.encode()+b'>\n'+pred+masks))
        clean=cpp(cc,w,[*incdir,*pp]).stdout
        g=run([*ref,*incdir,*pp],w).stdout
        assert mask_tokens(clean)==mask_tokens(g),(clean,g)
        cpp(cc,w,[*incdir,*obj])
        keep=(w/'unit.o').read_bytes()
        deps=b'unit.o: unit.c inc/asm-generic/ioctl.h\n'
        assert (w/'unit.d').read_bytes()==deps
        source(w,'flat.c',g)
        cpp(old,w,['-c','flat.c'])
        assert (w/'flat.o').read_bytes()==keep
        run([*ref,'-static','-no-pie','-Wl,-z,text','unit.o','driver.c','-o','mixed'],w)
        run([w/'mixed'],w)

        quoted=(b'#include <'+name.encode()+b'>\n#define RAW(x) #x\n#define FWD(x) RAW(x)\n'
                b'FWD(_IOC_NRMASK)\n#undef _IOC_NRBITS\n#define WIDTH 4\n#define _IOC_NRBITS WIDTH\n'
                b'#if _IOC_NRMASK == 15\nFWD(_IOC_NRMASK)\n#endif\n'
                b'#undef _IOC_NRBITS\n#define _IOC_NRBITS MISSING\nFWD(_IOC_NRMASK)\n')
        source(w,'unit.c',phys(quoted))
        want=[b'"((1 << 8)-1)"', b'"((1 << 4)-1)"', b'"((1 << MISSING)-1)"']
        for cmds in ([cc,*incdir,*pp],[*ref,*incdir,*pp]):
            text=run(cmds,w,cozaic=cmds[0]==cc).stdout
            lines=[ln.strip() for ln in no_header_comments(text).splitlines() if ln.strip()]
            assert lines==want,(cmds[0],lines,want)

        source(w,'unit.c',phys(b'#include <'+name.encode()+b'>\n'+masks))
        source(w,'Makefile',makefile)
        (w/'unit.o').unlink()
        (w/'unit.d').unlink()
        for f in (w/'unit.c',header,w/'driver.c'):
            os.utime(f,(1699999999,1699999999))
        cmd=[make,'-rR','--no-print-directory','check','REF='+shlex.join(list(map(str,ref))),
             'COZAIC='+shlex.quote(str(cc))]
        run(cmd,w)
        run([w/'check'],w)
        run([*cmd,'-q'],w)
        times={}
        for f in ('check','unit.o','driver.o'):
            os.utime(w/f,(1700000000,1700000000))
            times[f]=(w/f).stat().st_mtime_ns
        changed=re.sub(rb'(?m)^(#define _IOC_NRBITS[ \t]+)8\r?$',rb'\g<1>7',bounded,count=1)
        assert changed!=bounded
        header.write_bytes(phys(changed))
        os.utime(header,(1700000001,1700000001))
        run([*cmd,'-q'],w,1)
        run(cmd,w)
        assert {f for f,t in times.items() if (w/f).stat().st_mtime_ns!=t}=={'check','unit.o'}
        assert (w/'unit.d').read_bytes()==deps
        run([w/'check','edited'],w)
        run([*cmd,'-q'],w)
        accepted.append(dict(ending=label,base_elf=sha256(keep).hexdigest(),
                             edited_elf=sha256((w/'unit.o').read_bytes()).hexdigest(),
                             first_value=[255,127],forwarded=[x.decode() for x in want]))

        sized=b'((1 << N)-1)'
        sized=sized.replace(b' ',b' '*(129-len(sized)),1)
        assert len(sized)==128
        prefixes=[
            (b'((1+2) << 3) | 1', b'25'),
            (b'1 + (8 >> 2)', b'3'),
            (b'1+2+3+4+(8 >> 2)', b'12'),
            (b"('A' >> 1) + 2", b'34'),
            (b'8 >> -(1-3)', b'2'),
            (b'1+(2 << (N+1))', b'17'),
        ]
        examples=b''.join(b'#define G ('+left+b')\n#if G == '+right+b'\nyes\n#endif\n#undef G\n'
                          for left,right in prefixes)
        examples=b'#define N 2\n'+examples+b'#define G '+sized+b'\n#if G == 3\nyes\n#endif\n'
        source(w,'unit.c',phys(examples))
        assert cpp(cc,w).stdout.split()==run([*ref,*pp],w).stdout.split()==[b'yes']*(len(prefixes)+1)
        source(w,'unit.c',phys(b'#if 1 <'+bytes([92,10])+b'< 2 == 4\nyes\n#endif\n'))
        assert cpp(cc,w).stdout.split()==run([*ref,*pp],w).stdout.split()==[b'yes']
        source(w,'unit.c',phys(b'#define G ((1 /* shift\n*/ << 2)-1)\n#if G == 3\nyes\n#endif\n'))
        assert cpp(cc,w).stdout.split()==run([*ref,*pp],w).stdout.split()==[b'yes']

        paths=[w/'unit.o',w/'unit.d']
        held=[stamp(f) for f in paths]
        malformed=(
            ('assignment-left',b'#if 1 <<= 2\n#endif\n',b'<<',token_error,True),
            ('assignment-right-dead',b'#if 1 || (1 >>= 2)\n#endif\n',b'>>',token_error,True),
            ('negative-count',b'#if 1LL << -1\n#endif\n',b'<<',count_error,False),
            ('outside-word',b'#if 1U >> 64U\n#endif\n',b'>>',count_error,False),
            ('outside-u32',b'#if 1 >> 4294967296ULL\n#endif\n',b'>>',count_error,False),
            ('signed-overflow',b'#if 1LL << 63U\n#endif\n',b'<<',overflow,False),
            ('negative-left-zero-count',b'#if (-1LL << 0)\n#endif\n',b'<<',overflow,False),
            ('next-shift-count',b'#if 1 << (0-1)\n#endif\n',b'<<',count_error,False),
        )
        for name_,src,look,reason,unchanged in malformed:
            data=phys(src)
            expected=diagnostic(data,data.index(look),reason)
            source(w,'unit.c',data)
            for opts in (pp,obj):
                assert cpp(cc,w,opts,1).stderr==expected
                if unchanged:assert cpp(old,w,opts,1).stderr==expected
                else:assert token_error in cpp(old,w,opts,1).stderr
                assert [stamp(f) for f in paths]==held
            refused.append(dict(mode=label,case=name_,error=expected.decode().strip()))
        for name_,spelling in (
            ('lone-unary-name',b'(-N)'),('old-nesting',b'(1+(2))'),('space-inside-shift',b'((1 < < 2)-1)'),
            ('assignment-in-group',b'((1 >>= 2)-1)'),('call',b'((fn(N) << 1)-1)'),
            ('one-too-wide',sized.replace(b' ',b'  ',1)),('missing-close',b'((1 >> 0)'),
        ):
            data=phys(b'#define N 2\n#define G '+spelling+b'\n')
            expected=diagnostic(data,data.index(spelling),group_error)
            source(w,'unit.c',data)
            assert cpp(cc,w,status=1).stderr==cpp(old,w,status=1).stderr==expected
            assert cpp(cc,w,obj,1).stderr==expected and [stamp(f) for f in paths]==held
            refused.append(dict(mode=label,case=name_,error=expected.decode().strip()))
        cyclic=phys(b'#define G ((1 << N)-1)\n#define N G\n#if defined(G)\n#if G\n#endif\n#endif\n')
        source(w,'unit.c',cyclic)
        r=cpp(cc,w,status=1)
        assert r.stderr==b'unit.c:4:5: error: recursive grouped macro expansion is unsupported\n'
        assert cpp(cc,w,obj,1).stderr==r.stderr and [stamp(f) for f in paths]==held
        refused.append(dict(mode=label,case='late-cycle',error=r.stderr.decode().strip()))
        reserved=phys(quoted.replace(b'#define _IOC_NRBITS MISSING\n',b''))
        source(w,'unit.c',reserved)
        r=cpp(cc,w,[*incdir,*pp],1)
        assert r.stderr.startswith(b'unit.c:12:5: error: grouped macro name must resolve')
        assert cpp(cc,w,[*incdir,*obj],1).stderr==r.stderr and [stamp(f) for f in paths]==held
        refused.append(dict(mode=label,case='reserved-unbound',error=r.stderr.decode().strip()))
        # The held output is still reproducible at the end of the refusal series.
        source(w,'unit.c',phys(b'#include <'+name.encode()+b'>\n'+masks))
        header.write_bytes(phys(changed))
        cpp(cc,w,[*incdir,*obj])
        assert [f.read_bytes() for f in paths]==[x[0] for x in held]

(out/'manifest.json').write_text(json.dumps(dict(
    defined_tests_per_ending=len(checks)+len(prefixes)+3,pins=pins,accepted=accepted,
    refused=refused,full_before=pre.decode().strip(),full_after='pristine header and mixed link passed'),indent=2)+'\n')
print(f'PASS {len(checks)+len(prefixes)+3} defined expressions per ending, {len(refused)} refusal/hold probes; '
      'pinned ioctl and PMU headers, mixed GCC ELF and two selective Make rebuilds')
