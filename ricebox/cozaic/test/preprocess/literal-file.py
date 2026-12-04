#!/usr/bin/env python3
"""Literal spans vs edits, source offsets, and pinned GCC at the real CLI."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
p.add_argument('--baseline', type=Path, help='also compare unmodified Cozaic byte for byte')
p.add_argument('--elf-results', type=Path, help='export the complete pinned ELF constants fixture for Chrome')
a = p.parse_args()
cozaic = str(a.compiler.resolve())
baseline = str(a.baseline.resolve()) if a.baseline else None
root = a.reference_root.resolve()
gcc = str(root/'usr/bin/gcc')
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES',
          'MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES'):
    env.pop(k, None)


def run(cmd, cwd=None, *, accepted=True, path=None):
    r = subprocess.run(cmd, cwd=cwd, env=env if path is None else {**env, 'PATH': path},
                       timeout=10, capture_output=True)
    assert (r.returncode == 0) == accepted, (cmd, r.returncode, r.stdout, r.stderr)
    return r


version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
assert version == '16.2.0', version
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
strict_gcc = [*gcc, '-std=c11', '-pedantic-errors']
oracle = os.environ.get('CC_ORACLE', 'cc')
CAP = 128 * 1024
plain = b"int fixture(void) { // literal line comment\r\n    return 7 / 1 + ('/' - 47);\r\n}"
nest = b'#include "part/outer.h"\nint fixture(void) { return local(); }\n'
repeat = b'int fixture(void) { return 3\n#include "part/plus.h"\n#include "part/plus.h"\n; }\n'
cases = (
    ('plain', {'unit.c': plain}, [], 7, plain + b'\n', b'unit.c'),
    ('nested', {'unit.c': nest, 'part/outer.h': b'#include "leaf.h"\n',
                'part/leaf.h': b'int local(void) { return 3; }'}, [], 3,
     b'\n\nint local(void) { return 3; }\nint fixture(void) { return local(); }\n',
     b'unit.c part/outer.h part/leaf.h'),
    ('repeated', {'unit.c': repeat, 'part/plus.h': b'+ 2'}, [], 7,
     b'int fixture(void) { return 3\n\n+ 2\n\n+ 2\n; }\n', b'unit.c part/plus.h'),
    ('predefine', {'unit.c': b'int fixture(void) { return VALUE; }\n'}, ['-DVALUE=23'], 23,
     b'int fixture(void) { return 23; }\n', b'unit.c'),
    ('commented-directive',
     {'unit.c': b'/*\n#define VALUE 2\n*/\n#define VALUE 11\nint fixture(void) { return VALUE; }\n'},
     [], 11, b'/*\n#define VALUE 2\n*/\n\nint fixture(void) { return 11; }\n', b'unit.c'),
)


def write(d, files):
    d.mkdir()
    for name, data in files.items():
        f = d/name
        f.parent.mkdir(exist_ok=True)
        f.write_bytes(data)


def compare_pre(d, flags, expected):
    args = [*flags, '-E', '-P', 'unit.c']
    r = run([cozaic, *args], d, path='')
    assert r.stdout == expected, (d.name, r.stdout[:256], expected[:256])
    if baseline:
        old = run([baseline, *args], d, path='')
        assert (r.stdout, r.stderr) == (old.stdout, old.stderr), d.name


with tempfile.TemporaryDirectory(prefix='cozaic-literal-') as t:
    t = Path(t)
    for name, files, flags, want, text, deps in cases:
        d = t/name
        write(d, files)
        compare_pre(d, flags, text)
        (d/'oracle.c').write_text(f'int fixture(void); int main(void) {{ return fixture() != {want}; }}\n')
        obj_args = [*flags, '-c', 'unit.c', '-o', 'unit.o', '-MMD']
        run([cozaic, *obj_args], d, path='')
        assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
        data = (d/'unit.o').read_bytes()
        if baseline:
            run([baseline, *obj_args], d, path='')
            assert (d/'unit.o').read_bytes() == data, name
            assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
        for comp in ([cozaic], gcc):
            run([*comp, *obj_args], d)
            assert (d/'unit.d').read_bytes() == b'unit.o: ' + deps + b'\n', name
            run([oracle, 'oracle.c', 'unit.o', '-o', 'check'], d)
            run(['./check'], d)

    # Empty roots/headers, exact capacity with and without an include,
    # and synthetic final LF in the included frame.
    for i, (files, expected) in enumerate((
        ({'unit.c': b''}, b''),
        ({'unit.c': b' ' * CAP}, b' ' * CAP + b'\n'),
        ({'unit.c': b'#include "empty.h"\n', 'empty.h': b''}, b'\n'),
        ({'unit.c': b'#include "large.h"\n', 'large.h': b' ' * (CAP-2) + b'\n'},
         b'\n' + b' ' * (CAP-2) + b'\n'),
    )):
        d = t/f'edge-{i}'
        write(d, files)
        compare_pre(d, [], expected)

    # Raw validation still precedes requesting includes. Offsets in
    # original root/headers are independent of the appended range size.
    failures = (
        ({'unit.c': b'#include "missing.h"\n \0\n'},
         b'unit.c:2:2: error: source must be non-NUL ASCII'),
        ({'unit.c': b'// \x80\n'}, b'unit.c:1:4: error: source must be non-NUL ASCII'),
        ({'unit.c': b'ok\rbad\n'}, b'unit.c:1:3: error: only LF or CRLF'),
        ({'unit.c': b'// comment\n/* never closed'}, b'unit.c:2:1: error: unterminated block comment'),
        ({'unit.c': b'// keep\r\n   float not_allowed;\r\n'},
         b'unit.c:2:4: error: C keyword outside the implemented grammar'),
        ({'unit.c': b'#include "part/diag.h"\n', 'part/diag.h': b'// header\n   float nope;\n'},
         b'part/diag.h:2:4: error: C keyword outside the implemented grammar'),
        ({'unit.c': b'#include "large.h"\n', 'large.h': b'  \n' + b' ' * (CAP-3)},
         b'large.h:2:1: error: expanded source exceeds 128 KiB'),
        ({'unit.c': b'#pragma once\n' * 4095 + b'#include "plus.h"\n', 'plus.h': b'+ 2'},
         b'plus.h:1:1: error: too many source locations'),
    )
    for i, (files, reason) in enumerate(failures):
        d = t/f'error-{i}'
        write(d, files)
        cmd = ['-c', 'unit.c', '-o', 'keep.o', '-MMD']
        (d/'keep.o').write_bytes(b'OLD-OBJ')
        (d/'keep.d').write_bytes(b'OLD-DEP')
        r = run([cozaic, *cmd], d, accepted=False, path='')
        assert not r.stdout and reason in r.stderr, (i, r)
        if baseline and b'unterminated block comment' not in reason:
            old = run([baseline, *cmd], d, accepted=False, path='')
            assert (r.returncode, r.stderr) == (old.returncode, old.stderr), (i,r,old)
        assert (d/'keep.o').read_bytes() == b'OLD-OBJ'
        assert (d/'keep.d').read_bytes() == b'OLD-DEP'

    # One or more numeric tail comments can enclose arbitrary inert
    # directive spellings. The next line after the last close is live.
    main = b'#include "part/tail.h"\nint fixture(void){return VALUE+LEAF;}\n'
    header = b"""#define VALUE 33 /* first
#include "must-not-read.h"
#endif
*/ /* second
#undef VALUE
*/ // final tail comment
#if 0
#define VALUE 19 /* masked
#include "also-must-not-read.h"
#else
*/ still_not_a_replacement_token
#endif
#include "leaf.h"
"""
    for label,line in (('lf',b'\n'),('crlf',b'\r\n')):
        d=t/('numeric-tail-'+label)
        write(d,{'unit.c':main.replace(b'\n',line),'part/tail.h':header.replace(b'\n',line),
                 'part/leaf.h':b'#define LEAF 8'+line})
        (d/'oracle.c').write_text('int fixture(void); int main(void){return fixture()!=41;}\n')
        for compiler in ([cozaic],strict_gcc):
            run([*compiler,'-c','unit.c','-MMD'],d)
            assert (d/'unit.d').read_bytes()==b'unit.o: unit.c part/tail.h part/leaf.h\n'
            run([oracle,'oracle.c','unit.o','-o','verify'],d)
            run(['./verify'],d)
        run([cozaic,'-c','unit.c','-MMD'],d,path='')
        kept=[(d/f).read_bytes() for f in ('unit.o','unit.d')]
        if baseline:
            run([baseline,'-c','unit.c','-MMD'],d,path='')
            assert kept==[(d/f).read_bytes() for f in ('unit.o','unit.d')]
        for suffix in (b'extra', b'#include "must-not-read.h"'):
            (d/'part/tail.h').write_bytes((b'#define VALUE 33 /* first\n*/ '+suffix+b'\n').replace(b'\n',line))
            expanded=run([cozaic,'-E','-P','unit.c'],d,path='').stdout
            assert b'33' in expanded and suffix.split()[0] in expanded
            assert kept==[(d/f).read_bytes() for f in ('unit.o','unit.d')]
        controls=(
            (b'#define VALUE 33 /* first\n*/\n   float still_at_original_line;\n',
             b'part/tail.h:3:4: error: C keyword outside the implemented grammar',True),
            (b'#define VALUE 33 /* no close\n#include "must-not-read.h"\n',
             b'part/tail.h:1:18: error: unterminated block comment',False),
        )
        for text, reason, gcc_accepts in controls:
            (d/'part/tail.h').write_bytes(text.replace(b'\n',line))
            bad=run([cozaic,'-c','unit.c','-MMD'],d,accepted=False,path='')
            assert not bad.stdout and reason in bad.stderr,(text,reason,bad.stderr)
            assert kept==[(d/f).read_bytes() for f in ('unit.o','unit.d')]
            if baseline and b'unterminated block comment' not in reason:
                prior=run([baseline,'-c','unit.c','-MMD'],d,accepted=False,path='')
                assert (prior.returncode,prior.stdout,prior.stderr)==(bad.returncode,bad.stdout,bad.stderr)
                assert kept==[(d/f).read_bytes() for f in ('unit.o','unit.d')]
            # Only check that GCC accepts the valid next physical line.
            # A missing LEAF is otherwise unrelated to tail admission.
            (d/'check.c').write_bytes(b'#include "part/tail.h"\nint fixture(void){return VALUE;}\n')
            run([*strict_gcc,'-c','check.c'],d,accepted=gcc_accepts)
        assert not list(d.rglob('.cozaic-*.tmp'))


def check_elf_header():
    header='local/elf-em.h'
    raw=(root/'usr/include/linux/elf-em.h').read_bytes()
    assert hashlib.sha256(raw).hexdigest()=='e72cca577a97d1fccc7f4e5d37b39b401a527a97f02e589255c247b63cb227d2'
    flattened,n=re.subn(rb'(?m)^(#define EM_NDS32[^\n]*)\n([^\n]*\*/)',rb'\1 \2',raw)
    assert n==1
    fields=tuple(re.findall(rb'(?m)^#define[ \t]+(EM_[A-Z0-9_]+)[ \t]+(0x[0-9A-Fa-f]+|[0-9]+)\b',raw))
    assert len(fields)==49
    names, spellings=zip(*fields)
    values=tuple(int(v,0) for v in spellings)
    assert values[names.index(b'EM_X86_64')]==62 and values[names.index(b'EM_NDS32')]==167
    include=(f'#include "{header}"\n'*2).encode()
    def selector(words):
        return (b'int machine_value(int n){\n'+b''.join(b'    if(n==%d)return %s;\n'%(i,w)
                for i,w in enumerate(words))+b'    return -1;\n}\n')
    source=include+selector(names)
    literal=selector(str(v).encode() for v in values)
    typed=include+b''.join(b'_Static_assert(_Generic(%s,int:1,default:0) && %s==%d,"machine value");\n'%(nam,nam,v)
                            for nam,v in zip(names,values))
    driver=f"""int machine_value(int);
int main(int argc,char **argv){{
    (void)argv;
    static const int want[]={{{','.join(map(str,values))}}};
    for(int i=0;i<{len(names)};++i)
        if(machine_value(i)!=want[i]+(argc==2 && i=={names.index(b'EM_NDS32')}))return 1;
    return machine_value(-1)!=-1 || machine_value({len(names)})!=-1;
}}
"""
    make=str(root/'usr/bin/make')
    assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
    source_name='elf-flags.c'
    deps=b'elf-flags.o: elf-flags.c local/elf-em.h\n'
    makefile=b"""app: elf-flags.o driver.o
	$(LINKER) -o $@ $^
elf-flags.o: elf-flags.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include elf-flags.d
"""
    edit=re.sub(rb'(?m)^(#define EM_NDS32[ \t]+)167\b',rb'\g<1>168',raw,count=1)
    assert edit!=raw
    if a.elf_results:
        out=a.elf_results.resolve()
        (out/'local').mkdir(parents=True,exist_ok=True)
        (out/header).write_bytes(raw)
        (out/source_name).write_bytes(source)
        (out/'elf-flags-driver.c').write_text(driver)
        (out/'elf-em-edited.h').write_bytes(edit)

    with tempfile.TemporaryDirectory(prefix='cozaic-elf-flags-') as temp:
        for lane,compiler in (('native',[cozaic]),('gcc',strict_gcc)):
            d=Path(temp)/lane
            write(d,{header:raw,source_name:source,'driver.c':driver.encode(),'Makefile':makefile})
            for f in d.rglob('*'):
                if f.is_file():os.utime(f,(1700000000,1700000000))
            cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(compiler),'LINKER='+oracle]
            run(cmd,d)
            run(['./app'],d)
            run([*cmd,'-q'],d)
            obj=(d/'elf-flags.o').read_bytes()
            assert (d/'elf-flags.d').read_bytes()==deps
            if lane=='native':
                (d/'typed.c').write_bytes(typed)
                run([*strict_gcc,'-c','typed.c'],d)
                pp=['-E','-P',source_name]
                expanded=run([cozaic,*pp],d,path='').stdout
                assert re.sub(rb'/\*.*?\*/',b' ',expanded,flags=re.S).split()==run([*strict_gcc,*pp],d).stdout.split()
                assert obj[:6]==b'\x7fELF\x02\x01' and obj[16:20]==b'\x01\0\x3e\0'
                assert b'There are no relocations' in run(['readelf','-Wr','elf-flags.o'],d).stdout
                (d/'literal.c').write_bytes(literal)
                run([cozaic,'-c','literal.c'],d,path='')
                assert (d/'literal.o').read_bytes()==obj
                (d/header).write_bytes(flattened)
                cmd_args=['-c',source_name,'-MMD']
                for cc in [cozaic]+([baseline] if baseline else []):
                    assert run([cc,*pp],d,path='').stdout==expanded
                    run([cc,*cmd_args],d,path='')
                    assert (d/'elf-flags.o').read_bytes()==obj and (d/'elf-flags.d').read_bytes()==deps
                if a.elf_results:
                    (out/'elf-flags.o').write_bytes(obj)
            outputs=('app','elf-flags.o','driver.o')
            for f in outputs:os.utime(d/f,(1700000001,1700000001))
            (d/header).write_bytes(edit)
            os.utime(d/header,(1700000002,1700000002))
            run([*cmd,'-q'],d,accepted=False)
            run(cmd,d)
            assert {f for f in outputs if (d/f).stat().st_mtime_ns!=1700000001*10**9}=={'app','elf-flags.o'}
            changed=(d/'elf-flags.o').read_bytes()
            assert changed!=obj and (d/'elf-flags.d').read_bytes()==deps
            run(['./app','edited'],d)
            run([*cmd,'-q'],d)
            if lane=='native' and a.elf_results:
                (out/'elf-flags-edited.o').write_bytes(changed)


check_elf_header()

print('PASS: literal root/headers; active predefines and multiline directives; '
      'GCC 16.2 mixed links and dependency parity; exact bytes, error order and locations; '
      'complete pinned elf-em.h (49 int constants), numeric/flattened ELF parity and isolated Make edit')
