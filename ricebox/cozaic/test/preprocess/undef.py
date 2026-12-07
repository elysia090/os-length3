#!/usr/bin/env python3
"""Macro map lifetime, capacity, and ordering at the real compiler entries."""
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
p.add_argument('--baseline', type=Path, help='check the old limit on the untouched errno header')
p.add_argument('--errno-results', type=Path, help='export errno and macro pressure cases for Chrome')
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
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
fixture = Path(__file__).resolve().parent.parent/'fixtures/source'
makefile = '''include config.mk
app: unit.o oracle.o
	$(LINKER) -o $@ $^
unit.o: unit.c config.mk
	$(COMPILE) $(CPPFLAGS) -c $< -MMD
oracle.o: oracle.c
	$(LINKER) -c $< -o $@
-include unit.d
'''
epoch = 1700000000
cases = (
    # The first -U removes a middle slot. The header's #undef later
    # removes the tail. The trailing -U is a no-op.
    ('-DKEEP_LEFT=1 -DVALUE=3 -DKEEP_TAIL=31 -UVALUE -D VALUE=7 -U UNSET', b'7 11 45\n'),
    # A flag-order edit changes the earlier expansion and moves the
    # header deletion back to the middle. Other values must not change.
    ('-DKEEP_LEFT=1 -U VALUE -D VALUE=8 -DKEEP_TAIL=31', b'8 11 45\n'),
)
sequence = (fixture/'undef.c').read_text()
unseeded = sequence[sequence.index('int before('):]

with tempfile.TemporaryDirectory(prefix='cozaic-undef-') as work:
    work = Path(work)
    for key, comp in (('cozaic', [cozaic]), ('gcc', gcc)):
        d = work/key
        (d/'local').mkdir(parents=True)
        (d/'Makefile').write_text(makefile)
        (d/'unit.c').write_text(unseeded)
        (d/'local/undef.h').write_bytes((fixture/'local/undef.h').read_bytes())
        (d/'oracle.c').write_text('''#include <stdio.h>
int before(void), unexpanded(void), after(void);
int main(void) { printf("%d %d %d\\n", before(), unexpanded(), after()); }
''')
        for name in ('unit.c', 'oracle.c', 'local/undef.h'):
            os.utime(d/name, (epoch, epoch))
        build = [make, '-rR', '--no-print-directory', 'app', 'COMPILE='+shlex.join(comp), 'LINKER='+oracle]
        results = []
        for i, (flags, want) in enumerate(cases):
            (d/'config.mk').write_text('CPPFLAGS := '+flags+'\n')
            os.utime(d/'config.mk', (epoch + i*2, epoch + i*2))
            run([*build, '-q'], d, status=1)
            run(build, d)
            run([*build, '-q'], d)
            assert run(['./app'], d).stdout == want
            assert (d/'unit.d').read_bytes() == b'unit.o: unit.c local/undef.h\n'
            results.append((d/'unit.o').read_bytes())
            for name in ('unit.o', 'oracle.o', 'app'):
                os.utime(d/name, (epoch + i*2+1, epoch + i*2+1))
        assert results[0] != results[1]
        # Explicitly exercise stdin with no project file or Linux host fallback.
        for args, result in (
            (['-DVALUE=7', '-UVALUE'], b'VALUE'),
            (['-U', 'VALUE', '-DVALUE=8'], b'8'),
            (['-DVALUE=7', '-U', 'VALUE', '-DVALUE=8'], b'8'),
        ):
            mode = [*comp, *args, '-E', '-P', '-x', 'c', '-']
            r = run(mode, d, stdin=b'int value = VALUE;\n', settings=no_tools if key == 'cozaic' else env)
            assert r.stdout == b'int value = '+result+b';\n', r

    d = work/'cozaic'
    (d/'unit.c').write_text(sequence)
    cmd = [cozaic, '-c', 'unit.c', '-MMD']
    run(cmd, d, settings=no_tools)
    saved = [(d/i).read_bytes() for i in ('unit.o', 'unit.d')]
    for args, status, diag in (
        (['-U'], 2, b'-U needs a macro name'),
        (['-U', ''], 2, b'-U needs a macro name'),
        (['-U1VALUE'], 1, b'invalid command-line macro name for -U'),
        (['-UVALUE=1'], 1, b'invalid command-line macro name for -U'),
        (['-U', 'VALUE '], 1, b'invalid command-line macro name for -U'),
        (['-U'+'A'*64], 1, b'invalid command-line macro name for -U'),
        (['-UVALUE']*129, 2, b'too many command-line macro options'),
    ):
        r = run([*cmd, *args], d, status=status, settings=no_tools)
        assert diag in r.stderr and not r.stdout, r
        assert [(d/i).read_bytes() for i in ('unit.o', 'unit.d')] == saved
    (d/'local/undef.h').write_text('// preceding line\n#undef VALUE extra\n')
    r = run(cmd, d, status=1, settings=no_tools)
    assert b'local/undef.h:2:8: error: #undef requires one bounded macro name' in r.stderr, r
    assert [(d/i).read_bytes() for i in ('unit.o', 'unit.d')] == saved
    # Recover one slot from a full table. The untouched tail still expands;
    # the old name does not get accidentally revived by the insertion.
    full = ''.join(f'#define K{i:03d} {i}\n' for i in range(256))
    full += '#undef K031\n#define NEW 2\nint a = K255 + NEW;\nint K031;\n'
    (d/'unit.c').write_text(full)
    r = run([cozaic, '-E', '-P', 'unit.c'], d, settings=no_tools)
    assert r.stdout.endswith(b'int a = 255 + 2;\nint K031;\n')
    assert not list(d.rglob('.cozaic-*.tmp'))


def errno_header(work):
    h = (root/'usr/include/bits/errno.h').read_bytes()
    assert hashlib.sha256(h).hexdigest() == '1760adb5572357ae1fa93625bd501e975c1ba03fdb3f97fc4fce46398772ae7b'
    names = re.findall(rb'^#define +([A-Z0-9_]+) +[A-Z0-9_]+$', h, re.M)
    assert len(names) == len(set(names)) == 134
    assert names[-1] == b'EHWPOISON'
    assert len(re.findall(rb'^#define +[A-Z0-9_]+ +[A-Z][A-Z0-9_]+$', h, re.M)) == 3
    edited, edits = re.subn(rb'^(#define EAGAIN +)11$', rb'\g<1>12', h, flags=re.M)
    assert edits == 1
    source = b'#include "bits/errno.h"\nint errno_at(unsigned i) {\n'
    source += b''.join(b'    if(i==%d) return %s;\n' % (i, v) for i, v in enumerate(names))
    source += b'    return -1;\n}\nint errno_is_signed(void) {return -1 < EHWPOISON;}\n'
    driver = b"""#include <stdio.h>
int errno_at(unsigned), errno_is_signed(void);
int main(void) {
    if (errno_at(134)!=-1 || !errno_is_signed()) return 1;
    for (unsigned i=0; i<134; ++i) printf("%d%c",errno_at(i),i==133?'\\n':' ');
    return 0;
}
"""
    strict = [*gcc, '-std=c11', '-pedantic-errors']
    outputs = {}
    for lane, compile_with in (('reference', strict), ('native', [cozaic])):
        d = work/lane
        (d/'bits').mkdir(parents=True)
        header = d/'bits/errno.h'
        header.write_bytes(h)
        (d/'unit.c').write_bytes(source)
        (d/'oracle.c').write_bytes(driver)
        (d/'config.mk').write_text('CPPFLAGS :=\n')
        (d/'Makefile').write_text(makefile)
        for name in ('unit.c', 'oracle.c', 'config.mk'):
            os.utime(d/name, (epoch, epoch))
        build = [make, '-rR', '--no-print-directory', 'app', 'COMPILE='+shlex.join(compile_with), 'LINKER='+oracle]
        if lane == 'native' and a.baseline:
            diag = run([str(a.baseline.resolve()), '-c', 'unit.c'], d, status=1, settings=no_tools)
            assert b'bits/errno.h:129:9: error: too many object-like macros' in diag.stderr
            assert not (d/'unit.o').exists()
        for i, data in enumerate((h, edited)):
            header.write_bytes(data)
            os.utime(header, (epoch+i*2, epoch+i*2))
            run([*build, '-q'], d, status=1)
            run(build, d)
            run([*build, '-q'], d)
            assert (d/'unit.d').read_bytes() == b'unit.o: unit.c bits/errno.h\n'
            result = run(['./app'], d).stdout
            if lane == 'reference':
                pp = run([*strict, '-E', '-P', 'unit.c'], d).stdout
                outputs[i] = (result, pp)
            else:
                assert result == outputs[i][0]
                (d/'numeric.c').write_bytes(outputs[i][1])
                run([cozaic, '-c', 'numeric.c'], d, settings=no_tools)
                assert (d/'unit.o').read_bytes() == (d/'numeric.o').read_bytes()
                if a.errno_results:
                    (a.errno_results/('edited.o' if i else 'raw.o')).write_bytes((d/'unit.o').read_bytes())
                    (a.errno_results/('edited.out' if i else 'raw.out')).write_bytes(result)
            builds = ('unit.o', 'oracle.o', 'app')
            if i:
                assert {f for f in builds if (d/f).stat().st_mtime_ns != (epoch+1)*10**9} == {'unit.o', 'app'}
            else:
                for f in builds:
                    os.utime(d/f, (epoch+1, epoch+1))
    r0, r1 = (outputs[k][0].split() for k in (0, 1))
    assert len(r0) == len(r1) == 134
    assert [names[i] for i in range(134) if r0[i] != r1[i]] == [b'EAGAIN', b'EWOULDBLOCK']
    assert (r0[-1], r1[-1], r0[names.index(b'EAGAIN')], r1[names.index(b'EAGAIN')]) == (b'133', b'133', b'11', b'12')
    if a.errno_results:
        for name, data in (('errno.c', source), ('errno.h', h), ('edited.h', edited), ('driver.c', driver)):
            (a.errno_results/name).write_bytes(data)


def tokens(text):
    return re.findall(rb'\w+|[^\s\w]', text)


def pressure(d):
    prefix = b''.join(b'#define K%03d %d\n' % (i, i) for i in range(253))
    prefix += b'#define VALUE 17\n#define LOOP_ALIAS HIGH_ALIAS\n'
    full = prefix + b'#define HIGH_ALIAS LOOP_ALIAS\n'
    src = full + b"""HIGH_ALIAS
#undef K031
HIGH_ALIAS
#undef LOOP_ALIAS
#define LOOP_ALIAS HIGH_AGAIN
#define HIGH_AGAIN VALUE
int after_alias(void){return HIGH_ALIAS;}
#undef HIGH_AGAIN
#define TOP(x) TOP(x) NEXT(x)
TOP(7)
#undef K099
#define NEXT(x) ((x)+2)
TOP(8)
"""
    fresh = b"""#if defined(HIGH_ALIAS) || defined(LOOP_ALIAS) || defined(K030) || defined(EHWPOISON)
#error stale macro name
#endif
#define TOP(x) ((x)+7)
int fresh(void){return TOP(8);}
"""
    files = {'pressure.c': src, 'almost.c': prefix+b'int almost(void){return K252+VALUE;}\n',
             'reject.c': full+b'#define EXTRA 0\n', 'fresh.c': fresh}
    for name, data in files.items():
        (d/name).write_bytes(data)
    pp = run([cozaic, '-E', '-P', 'pressure.c'], d, settings=no_tools).stdout
    ref = run([*gcc, '-std=c11', '-pedantic-errors', '-E', '-P', 'pressure.c'], d).stdout
    assert tokens(pp) == tokens(ref)
    assert pp.count(b'HIGH_ALIAS') == 2 and b'return 17;' in pp
    for name in ('almost', 'fresh'):
        run([cozaic, '-c', name+'.c', '-MMD'], d, settings=no_tools)
    files['pressure.i'] = pp
    for name in ('almost', 'fresh'):
        files[name+'.o'] = (d/(name+'.o')).read_bytes()
    diag = run([cozaic, '-c', 'reject.c', '-o', 'fresh.o', '-MMD'], d, status=1, settings=no_tools)
    assert b'reject.c:257:9: error: too many object-like macros' in diag.stderr
    assert (d/'fresh.o').read_bytes() == files['fresh.o']
    assert (d/'fresh.d').read_bytes() == b'fresh.o: fresh.c\n'
    assert not list(d.rglob('.cozaic-*.tmp'))
    if a.errno_results:
        for name, data in files.items():
            (a.errno_results/name).write_bytes(data)

    # Every option has a long, distinct immutable name; reusing the
    # definition scratch would alias all of them to the last option.
    names = [f'C{i:03d}'+'X'*59 for i in range(128)]
    args = ['-D'+names[0]] + [arg for i in range(1,128) for arg in ('-D', f'{names[i]}={i}')]
    source = ''.join(f'#define M{i:03d} {i}\n' for i in range(128))
    source += f'int words(void){{return {names[0]}+{names[127]}+M127;}}\n'
    (d/'mixed.c').write_text(source)
    pp = run([cozaic, *args, '-E', '-P', 'mixed.c'], d, settings=no_tools).stdout
    assert pp.endswith(b'int words(void){return 1+127+127;}\n')
    assert tokens(run([*gcc, *args, '-E', '-P', 'mixed.c'], d).stdout) == tokens(pp)


def name_keys(d):
    longest = 'ABC'+'X'*59+'A'
    past_limit = longest+'B'
    source = f"""#define A 2
#define AB 3
#define ABC 5
#define aBC 7
#define ABC0 11
#define ABC1 13
#define WRAP(x) ((x))
#define LATE ABC1
#if !defined(A) || !defined(AB) || !defined(ABC) || !defined(aBC) || defined(ABC2)
#error exact short names or suffix mismatch
#endif
int keys_pre(void){{return WRAP(A+AB+ABC+aBC+ABC0+LATE);}}
#undef ABC0
#define ABC2 17
#define WITH(x) ((x)+ABC2)
#undef ABC1
#define ABC1 19
int keys_post(int ABC0){{return WITH(ABC0+LATE);}}
#define {longest} 31
int keys_long(int {past_limit}){{return {past_limit}+{longest};}}
"""
    (d/'keys.c').write_text(source)
    (d/'keys-driver.c').write_text("""int keys_pre(void), keys_post(int), keys_long(int);
int main(void){return keys_pre()!=41 || keys_post(23)!=59 || keys_long(41)!=72;}
""")
    ref = [*gcc, '-std=c11', '-pedantic-errors']
    literal = run([*ref, '-E', '-P', 'keys.c'], d).stdout
    assert tokens(literal) == tokens(run([cozaic, '-E', '-P', 'keys.c'], d, settings=no_tools).stdout)
    (d/'literal.c').write_bytes(literal)
    run([cozaic, '-c', 'keys.c', '-MMD'], d, settings=no_tools)
    run([cozaic, '-c', 'literal.c'], d, settings=no_tools)
    run([*ref, '-c', 'keys.c', '-o', 'reference.o'], d)
    saved = (d/'keys.o').read_bytes()
    assert saved == (d/'literal.o').read_bytes()
    for name in ('keys.o', 'reference.o'):
        run([oracle, 'keys-driver.c', name, '-o', 'verify-keys'], d)
        run(['./verify-keys'], d)
    for name, diagnosis in (('ABC2', 'conflicting macro definition'), (past_limit, 'macro name exceeds capacity')):
        (d/'bad.c').write_text(source+f'#define {name} 29\n')
        bad = run([cozaic, '-c', 'bad.c', '-o', 'keys.o', '-MMD'], d, status=1, settings=no_tools)
        assert f'bad.c:{len(source.splitlines())+1}:9: error: {diagnosis}'.encode() in bad.stderr
        assert (d/'keys.o').read_bytes() == saved and (d/'keys.d').read_bytes() == b'keys.o: keys.c\n'

    # Equal keys at the CLI boundary: -U must remove the exact suffix,
    # and the remaining argv-backed name must still expand in source.
    twin = longest[:-1]+'B'
    args = [f'-D{longest}=31', '-D', f'{twin}=37', '-U', longest]
    (d/'argv.c').write_text(f'int x(int {longest}){{return {longest}+{twin};}}\n')
    pp = run([cozaic, *args, '-E', '-P', 'argv.c'], d, settings=no_tools).stdout
    assert pp.strip() == f'int x(int {longest}){{return {longest}+37;}}'.encode()
    assert tokens(pp) == tokens(run([*ref, *args, '-E', '-P', 'argv.c'], d).stdout)
    if a.errno_results:
        (a.errno_results/'keys.c').write_text(source)
        (a.errno_results/'keys.o').write_bytes(saved)


if a.errno_results:
    a.errno_results.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-macro-capacity-') as d:
    work = Path(d)
    errno_header(work)
    pressure(work)
    name_keys(work)

print('PASS: GNU Make '+run([make, '--version']).stdout.decode().splitlines()[0].removeprefix('GNU Make ') +
      ', pinned GCC 16.2.0, ordered -D/-U, header #undef, stdin parity, table reuse and retained outputs; ' +
      'all 134 unchanged musl bits/errno.h bindings and isolated alias edit; 255/256/257 macro, slot reuse and exact name-key cases')
