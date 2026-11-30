#!/usr/bin/env python3
"""Bounded guards and empty macros through real Cozaic, GCC and Make."""
import argparse
import hashlib
import os
import random
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
p.add_argument('--baseline', type=Path)
p.add_argument('--results', type=Path, help='export the full-header cases for Chrome')
a = p.parse_args()
cozaic = str(a.compiler.resolve())
root = a.reference_root.resolve()
gcc = str(root/'usr/bin/gcc')
make = str(root/'usr/bin/make')
oracle = os.environ.get('CC_ORACLE', 'cc')
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for k in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
          'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(k, None)
no_tools = {**env, 'PATH': ''}


def run(cmd, cwd=None, *, stdin=None, status=0, settings=env):
    r = subprocess.run(cmd, cwd=cwd, input=stdin, env=settings, capture_output=True, timeout=10)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


target = run([gcc, '-dumpmachine']).stdout.decode().strip()
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert version == '16.2.0', version
assert run([make, '--version']).stdout.splitlines()[0] == b'GNU Make 4.4.1'
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
strict_gcc = [*gcc, '-std=c11', '-pedantic-errors']
fixture = Path(__file__).resolve().parent/'fixture'
epoch = 1700000000
makefile = '''app: guards.o driver.o
	$(LINKER) -o $@ $^
guards.o: guards.c
	$(COMPILE) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include guards.d
'''

with tempfile.TemporaryDirectory(prefix='cozaic-guards-') as work:
    work = Path(work)
    for name, comp in (('cozaic', [cozaic]), ('gcc', gcc)):
        d = work/name
        (d/'local').mkdir(parents=True)
        (d/'Makefile').write_text(makefile)
        (d/'driver.c').write_text('''#include <stdio.h>
int grouped(int);
int main(void) { printf("%d\\n", grouped(3)); }
''')
        shutil.copyfile(fixture/'guards.c', d/'guards.c')
        shutil.copyfile(fixture/'local/guard.h', d/'local/guard.h')
        for name in ('guards.c', 'driver.c', 'local/guard.h'):
            os.utime(d/name, (epoch, epoch))
        args = [make, '-rR', '--no-print-directory', 'app',
                'COMPILE='+shlex.join(comp), 'LINKER='+oracle]
        run(args, d)
        run([*args, '-q'], d)
        assert run(['./app'], d).stdout == b'11\n'
        deps = b'guards.o: guards.c local/guard.h\n'
        assert (d/'guards.d').read_bytes() == deps  # duplicate reads and inactive includes are absent
        for name in ('app','guards.o','driver.o'):
            os.utime(d/name, (epoch+1, epoch+1))
        header = d/'local/guard.h'
        header.write_bytes(header.read_bytes().replace(b'return 7', b'return 8'))
        os.utime(header, (epoch+2, epoch+2))
        run([*args, '-q'], d, status=1)
        run(args, d)
        run([*args, '-q'], d)
        assert run(['./app'], d).stdout == b'12\n'
        assert (d/'guards.d').read_bytes() == deps
        for flags, want in (
            ([], b''),
            (['-DEMPTY='], b'int enabled = 1;\n'),
            (['-DEMPTY=', '-UEMPTY'], b''),
        ):
            r = run([*comp, *flags, '-E', '-P', '-x', 'c', '-'], d,
                    stdin=b'#ifdef EMPTY\nint enabled = 1;\n#endif\n')
            assert b''.join(line for line in r.stdout.splitlines(keepends=True) if line.strip()) == want

        # Produce and link an actual object: #else does not re-evaluate a
        # predicate after the selected arm changes the macro map.
        shutil.copyfile(fixture/'otherwise.c', d/'otherwise.c')
        shutil.copyfile(fixture/'local/otherwise.h', d/'local/otherwise.h')
        run([*comp, '-c', 'otherwise.c', '-MMD'], d)
        deps = b'otherwise.o: otherwise.c local/otherwise.h\n'
        assert (d/'otherwise.d').read_bytes() == deps
        (d/'selected.c').write_text('int otherwise(void);\nint main(void) {return otherwise()!=20;}\n')
        run([oracle, 'selected.c', 'otherwise.o', '-o', 'selected'], d)
        run(['./selected'], d)

    d = work/'cozaic'
    pp = [cozaic, '-E', '-P', '-x', 'c', '-']
    data = b'#define EMPTY\nx EMPTY y\nx+EMPTY+1\nEMPTY\n'
    r = run(pp, d, stdin=data, settings=no_tools)
    assert r.stdout == b'\nx  y\nx+ +1\n\n', r.stdout
    deep = b'#ifdef PRESENT\n'*64 + b'int marker = 64;\n' + b'#endif\n'*64
    r = run([cozaic, '-DPRESENT=', *pp[1:]], d, stdin=deep, settings=no_tools)
    assert b'int marker = 64;' in r.stdout
    too_deep = b'#ifdef BAD\n' + deep + b'#endif\n'
    # Use and clear the last mask bit, repeat that depth, then use the
    # lowest bit. Generate expected output independently with pinned GCC.
    last = b'#ifdef SET\n'*63
    last += (b'#ifndef SET\n#else\nint end;\n#endif\n')*2
    last += b'#endif\n'*62 + b'#else\nint wrong;\n#endif\n'
    compare = ([cozaic, '-DSET=', *pp[1:]], [*gcc, '-DSET=', *pp[1:]])
    r, g = [run(cmd, d, stdin=last).stdout for cmd in compare]
    assert r.split() == g.split() == b'int end; int end;'.split()

    # Mix the three skip relations (s=0, s=d, 0<s<d) and reuse bits
    # at arbitrary depths. Check annotated else against its exact bare
    # twin, including masked levels and adjacent block/line comments.
    rng = random.Random(80421)
    def group(depth):
        directive = rng.choice(('#ifdef', '#ifndef'))
        name = rng.choice(('SET', 'UNSET'))
        pairs = []
        for _ in range(1+rng.randrange(3)):
            if depth and rng.randrange(2):
                pairs.append(group(depth-1))
            else:
                pairs.append(f'int mark_{rng.randrange(100000)};\n')
        then = ''.join(pairs)
        otherwise = '#else\n'+f'int mark_{rng.randrange(100000)};\n' if rng.randrange(3) else ''
        if otherwise and depth and rng.randrange(2):
            otherwise += group(depth-1)
        return f'{directive} {name}\n{then}{otherwise}#endif\n'
    for _ in range(100):
        data = ''.join(group(5) for _ in range(2)).encode()
        annotated = data.replace(b'#else\n', b'#else/**/ /* // **/ // #elif 1\n')
        r, g = [run(cmd, d, stdin=annotated).stdout for cmd in compare]
        bare = run(compare[0], d, stdin=data).stdout
        assert r == bare and r.split() == g.split(), (data, r, g)

    # The no-argument transitions recognize only same-line block trivia.
    for close in (b'#endif/**/', b'#endif /* text * / * */ /* second */ // last',
                  b'#endif /* ### */\r', b'#endif // old line-comment tail'):
        text = b'#if 1\n#if 0\nhidden\n' + close + b'\nkept\n' + close+b'\nend\n'
        r, g = [run(cmd, d, stdin=text).stdout for cmd in compare]
        assert r.split() == g.split() == [b'kept', b'end'], (close, r, g)
    for tail in (b'/**/', b' /* first * / **/ /* second */ // rest', b'/**/\r', b' // old line comment'):
        text = b'#if 0\nwrong\n#else'+tail+b'\nkept\n#endif\n'
        assert all(run(cmd, d, stdin=text).stdout.split()==[b'kept'] for cmd in compare), tail
    # GCC rejects a duplicate even if an outer group is not active.
    duplicate = b'#ifdef OUTER\n#ifdef INNER\n#else/**/\n#else /* duplicate */\n#endif\n#endif\n'
    assert b"'#else' after '#else'" in run([*gcc, *pp[1:]], d, stdin=duplicate, status=1).stderr
    tails = (
        (b'#if 0\n#else /* ok */ extra\n#endif\n', b'2:16: error: #else takes no argument', 1),
        (b'#if 1\n#else/**/extra\n#endif\n', b'2:10: error: #else takes no argument', 1),
        (b'#if 0\n#if 0\n#else /* ok */ extra\n#endif\n#endif\n', b'3:16: error: #else takes no argument', 0),
        (b'#if 0\n#else /*/\n#endif\n', b'2:7: error: #else takes no argument', 1),
        (b'#if 0\n#else /* first\nclose */\n#endif\n', b'2:7: error: #else takes no argument', 0),
        (b'#else/**/\n', b'1:1: error: #else has no matching conditional', 1),
        (b'#if 0\n#else/**/\n#elif 1\n#endif\n', b'3:1: error: #elif after #else', 1),
    )
    # GCC accepts cross-line comments and ignores junk at outer-masked
    # levels; the older bounded Cozaic rejection policy remains.
    for data, _, status in tails:
        run([*strict_gcc, *pp[1:]], d, stdin=data, status=status)
    saved = [(d/i).read_bytes() for i in ('guards.o', 'guards.d')]
    for data, msg in (
        (too_deep, b'guards.c:65:1: error: conditional nesting exceeds 64 groups'),
        (b'#endif\n', b'guards.c:1:1: error: #endif has no matching conditional'),
        (b'#ifdef UNKNOWN\n', b'guards.c:2:1: error: unterminated preprocessing conditional'),
        (b'#ifdef\n#endif\n', b'guards.c:1:7: error: conditional requires one bounded macro name'),
        (b'#ifdef UNKNOWN\n#endif extra\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#if 0\n#endif /* c */ extra\n', b'guards.c:2:16: error: #endif takes no argument'),
        (b'#if 0\n#endif /*/\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#if 0\n#endif /* c\n*/\n', b'guards.c:2:8: error: #endif takes no argument'),
        (b'#else\n', b'guards.c:1:1: error: #else has no matching conditional'),
        (b'#ifdef UNKNOWN\n#else extra\n#endif\n', b'guards.c:2:7: error: #else takes no argument'),
        *((data, msg) for data, msg, _ in tails),
        (duplicate, b'guards.c:4:1: error: #else after #else'),
        (b'#ifdef UNKNOWN\n#elifdef UNDEFINED\n#endif\n', b'unsupported preprocessing directive'),
        (b'#ifdef UNKNOWN\n  \0\n#endif\n', b'guards.c:2:3: error: source must be non-NUL ASCII'),
    ):
        (d/'guards.c').write_bytes(data)
        r = run([cozaic, '-c', 'guards.c', '-MMD'], d, status=1, settings=no_tools)
        assert msg in r.stderr and not r.stdout, (data[:50], r)
        assert [(d/i).read_bytes() for i in ('guards.o', 'guards.d')] == saved
    assert not list(d.rglob('.cozaic-*.tmp'))


def check_libc_header():
    path = 'local/libc-compat.h'
    raw = (root/'usr/include/linux/libc-compat.h').read_bytes()
    assert hashlib.sha256(raw).hexdigest() == 'bfd677efe3ec1a63ba05bd6318dee70863959960f02e6107a2fe49a89b60bf8b'
    stripped, edits = re.subn(rb'(?m)^(#else)[ \t]+/\*[^*]*\*/$', rb'\1', raw)
    assert edits==2
    names = tuple(dict.fromkeys(re.findall(rb'(?m)^#define[ \t]+(__UAPI_DEF_[A-Z0-9_]+)\b', raw)))
    assert len(names)==21
    xattr = b'__UAPI_DEF_XATTR'
    ifreq = b'__UAPI_DEF_IF_IFREQ'
    echo = b'__UAPI_DEF_IF_NET_DEVICE_FLAGS_LOWER_UP_DORMANT_ECHO'
    profiles = (
        ('default', b'', ()),
        ('libc-first', b'#define __GLIBC__ 1\n#define _NET_IF_H 1\n#define __USE_MISC 1\n'
                       b'#define _NETINET_IN_H 1\n#define _SYS_XATTR_H 1\n', tuple(n for n in names if n!=echo)),
        ('kernel-first', b'#define __GLIBC__ 1\n', ()),
        ('override', b'#define __UAPI_DEF_IF_IFREQ 0\n#define __UAPI_DEF_XATTR 0\n', (ifreq,xattr)),
    )
    include = (f'#include "{path}"\n'*2).encode()

    def selector(words):
        return (b'int libc_flag(int i){\n'+b''.join(b'    if(i==%d)return %s;\n'%(i,v)
                for i,v in enumerate(words))+b'    return -1;\n}\n')

    def words(text):
        return re.sub(rb'/\*.*?\*/|//[^\n]*', b' ', text, flags=re.S).split()

    if a.results:
        out = a.results.resolve()
        (out/'local').mkdir(parents=True,exist_ok=True)
        (out/path).write_bytes(raw)
    with tempfile.TemporaryDirectory(prefix='cozaic-libc-compat-') as temp:
        d = Path(temp)
        (d/'local').mkdir()
        header = d/path
        header.write_bytes(raw)
        cmd = ['-c','libc-compat.c','-MMD']
        deps = b'libc-compat.o: libc-compat.c local/libc-compat.h\n'
        pp = ['-E','-P','libc-compat.c']
        for profile,prefix,zeros in profiles:
            source = prefix+include+selector(names)
            values = tuple(b'0' if n in zeros else b'1' for n in names)
            typed = b''.join(b'_Static_assert(_Generic(%s,int:1,default:0) && %s==%s,"feature flag");\n'%(n,n,v)
                             for n,v in zip(names,values))
            driver = f"""int libc_flag(int);
int main(int argc,char **argv) {{
    (void)argv;
    static const int expected[]={{{b','.join(values).decode()}}};
    for(int i=0;i<{len(names)};i++) {{
        int want=argc==2 && i=={names.index(xattr)} ? 0 : expected[i];
        if(libc_flag(i)!=want)return 1;
    }}
    return libc_flag(-1)!=-1 || libc_flag({len(names)})!=-1;
}}
"""
            (d/'libc-compat.c').write_bytes(source)
            (d/'typed.c').write_bytes(source+typed)
            (d/'driver.c').write_text(driver)
            run([*strict_gcc,'-c','typed.c'], d)
            run([oracle,'driver.c','typed.o','-o','check'], d)
            run(['./check'], d)
            pre = run([cozaic,*pp],d,settings=no_tools).stdout
            literal = selector(values)
            assert words(pre)==words(run([*strict_gcc,*pp],d).stdout)==literal.split()
            run([cozaic,*cmd],d,settings=no_tools)
            blob = (d/'libc-compat.o').read_bytes()
            assert (d/'libc-compat.d').read_bytes()==deps
            (d/'literal.c').write_bytes(literal)
            run([cozaic,'-c','literal.c'],d,settings=no_tools)
            assert blob==(d/'literal.o').read_bytes()
            assert b'There are no relocations' in run(['readelf','-Wr','libc-compat.o'],d).stdout
            header.write_bytes(stripped)
            for compiler in [cozaic]+([str(a.baseline.resolve())] if a.baseline else []):
                assert run([compiler,*pp],d,settings=no_tools).stdout==pre
                run([compiler,*cmd],d,settings=no_tools)
                assert (d/'libc-compat.o').read_bytes()==blob and (d/'libc-compat.d').read_bytes()==deps
            header.write_bytes(raw)
            (d/'libc-compat.o').write_bytes(blob)
            run([oracle,'driver.c','libc-compat.o','-o','check'], d)
            run(['./check'], d)
            if a.results:
                stem=out/('libc-'+profile)
                stem.with_suffix('.c').write_bytes(source)
                stem.with_suffix('.o').write_bytes(blob)
                Path(str(stem)+'-driver.c').write_text(driver)
            if profile=='default':
                default_source, default_driver, default_object = source,driver,blob
        # Switch only one definition in a disposable copy after the raw
        # header has compiled. Both Make lanes retain the unrelated driver.
        marker = b'#ifndef __UAPI_DEF_XATTR\n#define __UAPI_DEF_XATTR\t\t1\n'
        assert raw.count(marker)==1
        (d/'Makefile').write_text(makefile.replace('guards','libc-compat'))
        (d/'libc-compat.c').write_bytes(default_source)
        (d/'driver.c').write_text(default_driver)
        for compiler in ([cozaic],strict_gcc):
            for f in ('libc-compat.o','libc-compat.d','driver.o','app'):
                (d/f).unlink(missing_ok=True)
            header.write_bytes(raw)
            for f in ('Makefile','libc-compat.c','driver.c',path):
                os.utime(d/f,(epoch,epoch))
            args = [make,'-rR','--no-print-directory','app','COMPILE='+shlex.join(compiler),'LINKER='+oracle]
            run(args,d)
            run(['./app'],d)
            run([*args,'-q'],d)
            before=(d/'libc-compat.o').read_bytes()
            assert (d/'libc-compat.d').read_bytes()==deps
            if compiler==[cozaic]:
                assert before==default_object
            outputs = ('app','libc-compat.o','driver.o')
            for f in outputs:
                os.utime(d/f,(epoch+1,epoch+1))
            header.write_bytes(raw.replace(marker,marker.replace(b'1\n',b'0\n')))
            os.utime(header,(epoch+2,epoch+2))
            run([*args,'-q'],d,status=1)
            run(args,d)
            assert {f for f in outputs if (d/f).stat().st_mtime_ns!=(epoch+1)*10**9}=={'app','libc-compat.o'}
            assert (d/'libc-compat.o').read_bytes()!=before and (d/'libc-compat.d').read_bytes()==deps
            run(['./app','edited'],d)
            run([*args,'-q'],d)


check_libc_header()

print('PASS: GCC 16.2.0 and GNU Make: duplicate guards, skipped comments and includes, '
      'empty macro spacing, header rebuild, 100 annotated alternate twins and retained outputs; '
      'all 21 flags from unchanged libc-compat.h across four profiles, numeric/stripped ELF identity')
