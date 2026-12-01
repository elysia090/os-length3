#!/usr/bin/env python3
"""C11 joined logical pairs: pinned CPP, physical locations, ELF and Make."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
for name in ('compiler', 'baseline', 'reference-root', 'results'):
    p.add_argument('--'+name, type=Path, required=True)
a = p.parse_args()
compiler, baseline, ref, results = map(Path.resolve,
    (a.compiler, a.baseline, a.reference_root, a.results))
env = {**os.environ, 'LC_ALL': 'C'}
for key in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
            'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
strict = {**env, 'PATH': ''}


def run(command, cwd=None, *, host=False, status=0):
    r = subprocess.run(command, cwd=cwd, env=env if host else strict,
                       capture_output=True, timeout=20)
    assert r.returncode == status, (command, r.returncode, r.stdout, r.stderr)
    return r


gcc = ref/'usr/bin/gcc'
target = run([gcc, '-dumpmachine'], host=True).stdout.decode().strip()
ver = run([gcc, '-dumpfullversion'], host=True).stdout.decode().strip()
assert ver == '16.2.0' and target.startswith('x86_64-')
oracle = [gcc, f'-B{ref}/usr/libexec/gcc/{target}/{ver}/', f'-B{ref}/usr/bin/',
          '-std=c11', '-pedantic-errors']
make = ref/'usr/bin/make'
assert run([make, '--version'], host=True).stdout.startswith(b'GNU Make 4.4.1\n')
linker = env.get('CC_ORACLE', 'cc')
cut = b'\\\n'
flags = ['-E', '-P', 'unit.c']
cases = []


def dir_for(name, inputs):
    cwd = results/name
    for path, data in inputs.items():
        f = cwd/path
        f.parent.mkdir(exist_ok=True, parents=True)
        f.write_bytes(data)
    return cwd


def tokens(text):
    # These witnesses emit only identifiers, decimal atoms and these
    # punctuators. Assert lexical completeness rather than ignoring bytes.
    stripped = re.sub(rb'/\*.*?\*/|//[^\n]*', b' ', text, flags=re.S)
    grammar = rb'[A-Za-z_][A-Za-z_0-9]*|[0-9]+|[(){};]'
    assert not re.sub(grammar, b'', stripped).strip(), stripped
    return re.findall(grammar, stripped)


def location(file, data, at):
    assert 0 <= at < len(data)
    return dict(file=file, line=data[:at].count(b'\n')+1,
                column=at-data.rfind(b'\n', 0, at))


def accepted(name, inputs, expected, *, values=None, mapped=None):
    cwd = dir_for(name, inputs)
    pp = run([compiler, *flags], cwd)
    gg = run([*oracle, *flags], cwd, host=True)
    assert not (pp.stderr or gg.stderr) and tokens(pp.stdout) == tokens(gg.stdout) == expected, name
    (cwd/'unit.i').write_bytes(pp.stdout)
    case = dict(name=name, inputs=list(inputs), pp='unit.i')
    if mapped:
        case['locate'] = [pp.stdout.index(mapped)]
        case['locations'] = [location('unit.c', inputs['unit.c'], inputs['unit.c'].index(mapped))]
    if values:
        deps = b'unit.o: unit.c '+b' '.join(k.encode() for k in inputs if k != 'unit.c')+b'\n'
        run([compiler, '-c', 'unit.c', '-MMD'], cwd)
        run([*oracle, '-c', 'unit.c', '-o', 'gcc.o', '-MMD', '-MF', 'gcc.d', '-MT', 'unit.o'], cwd, host=True)
        assert (cwd/'unit.d').read_bytes() == (cwd/'gcc.d').read_bytes() == deps
        (cwd/'driver.c').write_text(
            'int net_profile(void), alt_profile(void);\n'
            f'int main(void){{return net_profile()!={values[0]} || alt_profile()!={values[1]};}}\n')
        for obj in ('unit.o', 'gcc.o'):
            run([linker, 'driver.c', obj, '-o', 'check'], cwd, host=True)
            run(['./check'], cwd)
        case['object'] = 'unit.o'
    cases.append(case)
    return cwd


gap = 'conditional line splicing requires a continued line and retained whitespace'


def rejected(name, data, at, reason=gap, *, old=True):
    cwd = dir_for(name, {'unit.c': data})
    diag = {**location('unit.c', data, at), 'reason': reason}
    text = f'unit.c:{diag["line"]}:{diag["column"]}: error: {reason}\n'.encode()
    for cc in (compiler, baseline) if old else (compiler,):
        for cmd in (flags, ['-c', 'unit.c', '-o', 'keep.o', '-MMD']):
            for artifact in ('keep.o', 'keep.d'):
                (cwd/artifact).write_text(artifact)
            r = run([cc, *cmd], cwd, status=1)
            assert not r.stdout and r.stderr == text, (name, r.stderr, text)
            assert all((cwd/i).read_text() == i for i in ('keep.o', 'keep.d'))
    cases.append(dict(name=name, inputs=['unit.c'], error=diag))


def physical(b, ending):
    return b.replace(b'\n', ending)


header = 'local/libc-compat.h'
raw = (ref/'usr/include/linux/libc-compat.h').read_bytes()
assert hashlib.sha256(raw).hexdigest() == 'bfd677efe3ec1a63ba05bd6318dee70863959960f02e6107a2fe49a89b60bf8b'
one, two = (b'#if defined(_NET_IF_H) && defined(__USE_MISC)',
            b'#if defined(__USE_MISC) || defined (__USE_GNU)')
assert raw.count(one) == raw.count(two) == 1
split_and, split_or = b'&'+cut+b'&', b'|'+cut+b'|'
joined = raw.replace(one, one.replace(b'&&', split_and)).replace(two, two.replace(b'||', split_or))
prefix = b'#define __GLIBC__ 1\n#define _NET_IF_H 1\n#define _NETINET_IN_H 1\n'
expr = (b'#include "local/libc-compat.h"\n'
        b'int net_profile(void){return __UAPI_DEF_IF_IFREQ;}\n'
        b'int alt_profile(void){return __UAPI_DEF_IN6_ADDR_ALT;}\n')


def twin(name, source, raw_header, ending, values):
    w = dir_for(name, {'unit.c': source, header: physical(raw_header, ending)})
    out = run([baseline, *flags], w)
    assert not out.stderr
    (w/'unit.i').write_bytes(out.stdout)
    run([baseline, '-c', 'unit.c', '-MMD'], w)
    vec = tokens(out.stdout)
    assert len(vec) == 20 and tuple(int(item) for item in vec if item.isdigit()) == values
    return w, vec


def same_artifacts(a, b):
    for suffix in ('i', 'o', 'd'):
        assert (a/f'unit.{suffix}').read_bytes() == (b/f'unit.{suffix}').read_bytes()


profiles = (('both', b'#define __USE_MISC 1\n', (0, 0)), ('neither', b'', (1, 1)),
            ('or-only', b'#define __USE_GNU 1\n', (1, 0)))
for label, ending in (('lf', b'\n'), ('crlf', b'\r\n')):
    for name, definition, values in profiles:
        stem = label+'-'+name
        source = prefix+definition+expr
        old, vec = twin('inline-'+stem, source, raw, ending, values)
        inputs = {'unit.c': source, header: physical(joined, ending)}
        w = accepted(stem, inputs, vec, values=values)
        assert run([baseline, *flags], w, status=1).stderr == f'{header}:56:25: error: {gap}\n'.encode()
        same_artifacts(w, old)
    edited = joined.replace(one.replace(b'&&', split_and), one.replace(b'&&', split_or))
    assert edited != joined and len(edited) == len(joined)
    source = prefix+expr
    old, vec = twin('edited-inline-'+label, source, raw.replace(one, one.replace(b'&&', b'||')),
                    ending, (0, 1))
    w = accepted(label+'-edited', {'unit.c': source, header: physical(edited, ending)}, vec, values=(0, 1))
    same_artifacts(w, old)

# The actual pinned libevent condition already has a retained-gap
# continuation. Its additional LF/CRLF pair is isolated inside #elif.
visibility = (ref/'usr/include/event2/visibility.h').read_bytes()
assert hashlib.sha256(visibility).hexdigest() == '7a8a2ae1c0cbdc01282b994caa72bc33cc4e66cca399a791864dbec4ac8a674d'
event = re.search(rb'(?m)^# elif .*from extra import.*\\\n[^\n]*\n', visibility)[0]
assert event.count(b'||') == 1

for label, ending in (('lf', b'\n'), ('crlf', b'\r\n')):
    def accept(name, data, want, **kw):
        return accepted(label+'-'+name, {'unit.c': physical(data, ending)}, [want], **kw)

    for name, expr_, want in (
        ('and-short', b'0 '+split_and+b' (1/0)', b'other'),
        ('or-short', b'1 '+split_or+b' (1/0)', b'yes'),
        ('precedence', b'1 '+split_or+b' 0 '+split_and+b' 0', b'yes'),
        ('retained-left', b'1 '+split_and+b' '+cut+b'(0 '+split_or+b' 1)', b'yes'),
        ('retained-right', b'1 '+split_and+cut+b' (0 '+split_or+b' 1)', b'yes'),
        ('escaped-char', b"'\\\\' == 92 "+split_and+b' 1', b'yes'),
        ('after-comment', b'1 /* ignored && */ '+split_and+b' 1', b'yes'),
        ('after-physical-pair', b'1 && (0 '+split_or+b' 1)', b'yes'),
        ('macro-origin-separate', b'1 ALIAS (0 '+split_or+b' 1)', b'yes'),
    ):
        accept(name, b'#define OP &&\n#define ALIAS OP\n#if '+expr_+b'\nyes\n#else\nother\n#endif\n', want)
    accept('elif', b'#define EVENT_VISIBILITY_WANT_DLLIMPORT 1\n#if 0\nwrong\n'+
           event.replace(b'||', split_or)+b'  chosen\n#endif\n', b'chosen', mapped=b'chosen')
    accept('elif-skipped', b'#if 1\nwinner\n#elif 1 '+split_and+b' (1/0)\nwrong\n#endif\n', b'winner')
    accept('hidden-evaluation-skipped', b'#if 0\n#if 1 '+split_and+b' (1/0)\nwrong\n#endif\n#endif\nafter\n', b'after')

    before = b'#include "missing.h"\n#if 1 '
    for name, expr_ in (
        ('triple-left', b'&'+split_and+b' 1'),
        ('left-run', b'&&'+split_and+b' 1'),
        ('triple-right', split_and+b'& 1'),
        ('overlap', split_and+cut+b'& 1'),
        ('overlap-two-cuts', split_or+cut+cut+b'| 1'),
        ('opposite', b'&'+cut+b'| 1'),
        ('line-comment', b'// hidden '+split_or+b' 1'),
        ('block-comment', b'/* hidden '+split_and+b' 1 */'),
        ('hidden-before-later-bad', b'/* '+split_and+b' */ 1'+cut+b'2'),
        ('quoted', b"'"+split_and+b"'"),
        ('escape-quote', b'"old \\" literal '+split_or+b'"'),
        ('old-gap-before-pair', b'1'+cut+b'2 '+split_and+b' 1'),
    ):
        data = physical(before+expr_+b'\n#endif\n', ending)
        rejected(label+'-'+name, data, data.index(b'\\'+ending))
    # A proven earlier pair is not the first disallowed gap.
    for name, data0 in (
        ('later-number', before+split_and+b' 1'+cut+b'2\n#endif\n'),
        ('later-other', before+split_and+cut+b' + 1\n#endif\n#if 1'+cut+b'2\n#endif\n'),
        ('later-adjacent', before+split_and+cut+b'+1\n#endif\n'),
    ):
        data = physical(data0, ending)
        at = [m.start() for m in re.finditer(rb'\\\r?\n', data)][1 if name!='later-other' else 2]
        rejected(label+'-'+name, data, at, old=False)
    masked = physical(b'#if 0\n#if 1 /* '+split_and+b' */\nno\n#endif\n#endif\n', ending)
    rejected(label+'-masked-hidden', masked, masked.index(b'\\'))
    for name, expr_, at, reason in (
        ('bad-at-leader', split_and+b' 1', b'&', 'expected conditional operand'),
        ('live-rhs', b'1 '+split_and+b' (1/0)', b'/', 'division by zero in preprocessing condition'),
        ('checked-rhs', b'1 '+split_or+b' (2+)', b')', 'expected conditional operand'),
    ):
        data = physical(b'#if '+expr_+b'\n#endif\n', ending)
        rejected(label+'-'+name, data, data.index(at), reason, old=False)
        run([*oracle, *flags], results/(label+'-'+name), host=True, status=1)
    for name, data0, reason in (
        ('directive-head', b'#i'+cut+b'f 1\n#endif\n', 'line splicing is supported only in #if or #elif expressions'),
        ('ordinary', b'int f(int a){return a '+split_and+b' 1;}\n',
         'line splicing is supported only in #if or #elif expressions'),
        ('macro-body', b'#define F(x) ((x) '+split_and+b' (x))\n',
         'function macro line splicing requires a continued line and retained whitespace'),
        ('covered-directive', b'/*\n#if 1 '+split_and+b' 1\n*/\n',
         'line splicing is supported only in #if or #elif expressions'),
    ):
        data = physical(b'#include "missing.h"\n'+data0, ending)
        rejected(label+'-'+name, data, data.index(b'\\'+ending), reason)

# Make consumes the same exact dependency file for joined and inlined
# spelling. Change only the header's first operator in place.
scratch = Path(tempfile.mkdtemp(prefix='make-', dir=results)).name
work = dir_for(scratch, {'unit.c': prefix+expr, header: joined,
    'driver.c': b'int net_profile(void), alt_profile(void);\n'
                b'int main(int n,char **v){(void)v;return net_profile()!=(n==1)||alt_profile()!=1;}\n',
    'Makefile': b'app: unit.o driver.o\n\t$(LINKER) -o $@ $^\n'
                b'unit.o: unit.c\n\t$(COMPILER) -c $< -MMD\n'
                b'driver.o: driver.c\n\t$(LINKER) -c $< -o $@\n-include unit.d\n'})
cmd = [make, '-rR', '--no-print-directory', 'app', 'COMPILER='+str(compiler), 'LINKER='+linker]
epoch = 1700000000
for name in ('unit.c', header, 'driver.c', 'Makefile'):
    os.utime(work/name, (epoch, epoch))
run(cmd, work, host=True)
run(['./app'], work)
run([*cmd, '-q'], work, host=True)
old_obj = (work/'unit.o').read_bytes()
outputs = ('app', 'unit.o', 'driver.o')
for name in outputs:
    os.utime(work/name, (epoch+1, epoch+1))
(work/header).write_bytes(edited)
os.utime(work/header, (epoch+2, epoch+2))
run([*cmd, '-q'], work, host=True, status=1)
run(cmd, work, host=True)
run(['./app', 'edited'], work)
run([*cmd, '-q'], work, host=True)
assert (work/'unit.o').read_bytes() != old_obj and (work/'unit.d').read_bytes() == b'unit.o: unit.c local/libc-compat.h\n'
assert {name for name in outputs if (work/name).stat().st_mtime_ns != (epoch+1)*10**9} == {'app', 'unit.o'}
(results/'manifest.json').write_text(json.dumps(cases, indent=2)+'\n')
print(f'PASS: {len(cases)} condition-join cases, pinned GCC/Make, ELF/deps and original physical coordinates')
