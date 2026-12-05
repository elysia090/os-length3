#!/usr/bin/env python3
"""C2 token, dependency and publication contract against pinned GCC and Make."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for flag in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+flag, type=Path, required=True)
a = parser.parse_args()
co, old, root, out = map(Path.resolve, (a.compiler, a.baseline, a.reference_root, a.results))
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH', 'COMPILER_PATH',
            'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES',
            'MAKEFLAGS', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEFILES', 'MAKEOVERRIDES'):
    env.pop(key, None)
gcc, make = (root/'usr/bin'/name for name in ('gcc', 'make'))
target = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{target}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
pp = ['-E', '-P']
profile = 'x86_64-linux-musl'
cc_target = ['--target='+profile]
cc_dirs = ['-I', 'inc', '--sysroot=sys']
ref_dirs = ['-nostdinc', '-I', 'inc', '-isystem', 'sys/usr/include']
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(args, cwd=out, status=0):
    settings = dict(env, PATH='') if args[0] in (co, old) else env
    r = subprocess.run(args, cwd=cwd, env=settings, capture_output=True, timeout=30)
    assert r.returncode == status, (args, r.returncode, r.stdout[-800:], r.stderr)
    if status:
        assert not r.stdout, (args, r.stdout)
    return r


assert run([gcc, '-dumpmachine']).stdout.strip().decode() == target
assert run([gcc, '-dumpfullversion']).stdout == b'16.2.0\n'
assert run([make, '--version']).stdout.startswith(b'GNU Make 4.4.1\n')
lexer = re.compile(
    rb'(?:u8|[LuU])?"(?:[^"\\\n]|\\.)*"|[LuU]?\'(?:[^\'\\\n]|\\.)*\'|'
    rb'/\*[\s\S]*?\*/|//[^\n]*|'
    rb'[A-Za-z_]\w*|(?:[0-9]|\.[0-9])(?:[EePp][+-]|[A-Za-z0-9_.])*|'
    rb'%:%:|<<=|>>=|\.\.\.|->|\+\+|--|<<|>>|<=|>=|==|!=|&&|\|\||'
    rb'[+\-*/%&^|]=|##|<:|:>|<%|%>|%:|\S'
)


def tokens(text):
    return [s for s in lexer.findall(text) if not s.startswith((b'/*', b'//'))]


def files_at(name, files):
    cwd = out/name
    for key, data in files.items():
        path = cwd/key
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    return cwd


def inputs(files, **options):
    return dict(files=[[key, data.decode('ascii')] for key, data in files.items()], **options)


def full_pp(name, files, *, configure=False, deps=None, root_file='unit.c', locations=(),
            oracle_pragmas=False):
    cwd = files_at(name, files)
    opts = dict(includeRoot='inc', sysroot='sys', targetProfile=profile) if configure else {}
    new = run([co, *(cc_target+cc_dirs if configure else ()), *pp, root_file], cwd)
    oracle = run([*ref, *(ref_dirs if configure else ['-nostdinc']), *pp, root_file], cwd)
    assert not new.stderr and not oracle.stderr, (name, new.stderr, oracle.stderr)
    reference = oracle.stdout
    if oracle_pragmas:
        reference = re.sub(rb'(?m)^\s*#pragma[^\n]*\n', b'', reference)
    x, y = tokens(new.stdout), tokens(reference)
    assert x == y, (name, [(i, u, v) for i, (u, v) in enumerate(zip(x, y)) if u != v][:8],
                    x[-25:], y[-25:])
    offsets = [new.stdout.index(needle) for needle, _, _, _ in locations]
    where = [dict(file=file, line=line, column=col) for _, file, line, col in locations]
    manifest['preprocessed'].append(dict(name=name, root=root_file, text=new.stdout.decode('ascii'),
        dependencies=deps or list(files), offsets=offsets, locations=where, **inputs(files, **opts)))
    return cwd, x


macro_source = br"""#define ID(x) x
#define ID( x )    x /* same spelling */
#define PLUS(x,y) ((x)+(y))
#define APPLY PLUS
#define OPEN APPLY(
#define FWD(x) ID(x)
#define RAW(x) #x
#define SHOW(x) RAW(x)
#define STRPACK(x,...) #x ":" #__VA_ARGS__
#define EXP 1 ## e ## + ## 2
#define HEX 0x
#define JOIN(a,b,c,d,e) a ## b ## c ## d ## e
#define WIDE(x) L ## #x
#define HASH # %:%: #
#define MULTI 1 + 2
#define MULTI 1 /* separator */ + 2
#define f(a) a*f
#define A B
#define B A
ID(APPLY)
(7, 8)
OPEN 2,
5)
FWD(FWD)(42)
f(f)(9)
A B
APPLY
SHOW(APPLY)
SHOW(HASH)
SHOW(JOIN(1 + A,B + C, ,D + E,F + 2))
JOIN(HEX,F, ,1,U)
JOIN(, , , , )
WIDE(hello "world")
STRPACK(a /* gap */ b, c, d)
SHOW(MULTI)
EXP
#define SIGNS (- -1)
#define SHORT (-1-2-3-4)
#define TOKENS & &
SIGNS SHORT TOKENS
#define LITERALS L"seed" "\n" "more"
LITERALS
#define TEXT 33 /* cross-line
*/ #include "only-tokens.h"
TEXT
#define f2(a) a*g2
#define g2(a) f2(a)
f2(2)(9)
#define caf\u00e9(p\u00e9) p\U000000E9
caf\U000000E9(83)
#undef caf\u00E9
#ifdef caf\u00e9
#error UCN names are one identity
#endif
#if defined(MULTI) && !defined(MISSING) && ID(APPLY)(1,2) == 3 && (OPEN 3, 1) << 3) == 32
selected
#elif ID(APPLY)(1)
#error skipped arm
#endif
#if 1 || ((2 << 100) / 0)
short_circuit
#endif
#undef MULTI
#define MULTI & 4 || 0
#if (5 MULTI) && u'\xffff' == 65535
rebound
#endif
"""
full_pp('replacement-stream', {'unit.c': macro_source})
full_pp('pragma-rescan', {
    'unit.c': br'''#pragma unfamiliar tokens
#pragma STDC FP_CONTRACT OFF
_Pragma("unknown outside a macro")
#define APPLY(x) x("another unknown instruction")
#define OP _Pragma
#define OPEN (
#define STATE "STDC FENV_ACCESS DEFAULT"
#define CLOSE )
APPLY(OP)
OP OPEN
STATE CLOSE
#define TEXT(x) #x
#define EXPANDED_TEXT(x) TEXT(x)
EXPANDED_TEXT(OP)
#include "pragma.h"
#include "pragma.h"
tail
''',
    'pragma.h': b'#define DO_PRAGMA(x) _Pragma(#x)\nDO_PRAGMA(once)\nheader_once\n',
}, locations=[(b'header_once', 'pragma.h', 3, 1), (b'tail', 'unit.c', 17, 1)], oracle_pragmas=True)
many = b'+'.join(b'a ## b' for _ in range(12))
full_pp('paste-and-released-plans', {'unit.c':
    b'#define P(a,b) '+many+b'\nP(7,3)\n'+
    (b'#define TEMP '+b'1 '*160+b'\n#undef TEMP\n')*110+b'P(1,2)\n'})
chain = b''.join(f'#define A{i} A{i+1}\n'.encode() for i in range(249))
full_pp('long-disable-chain', {'unit.c':chain+b'#define A249 A50\nA0 A1 A249\n'})
deep = b'#define INTEGER (1)\n#if '+b'('*64+b'INTEGER'+b')'*64+b'\nselected\n#endif\n'
full_pp('condition-with-nested-replacement', {'unit.c':deep})

# Fill the table with equal-length names sharing a prefix. Removing a
# binding must preserve later definitions, including empty replacements.
mutation = [f'#define LOOKUP_{i:03d} {i}' if i%5 else f'#define LOOKUP_{i:03d}'
            for i in range(256)]
for i in (0, 255, 1, 128, 63, 127, 64, 65, 254, 5):
    name = f'LOOKUP_{i:03d}'
    mutation += [f'#undef {name}', f'#ifdef {name}', '#error deleted macro stayed live', '#endif',
                 f'#undef {name}', f'#define {name} {i+1000}', f'{name} LOOKUP_192 LOOKUP_190']
for i in range(256):
    mutation.append(f'LOOKUP_{i:03d}')
full_pp('macro-index-at-capacity', {'unit.c': ('\n'.join(mutation)+'\n').encode()})

pins = {
    'stdint.h':'b6e77f1611e56cf499233172cab8bc09c0f7d937f3daa5ad552e1712fc6663e5',
    'bits/alltypes.h':'a8990c268ef62ec2e6963e757a0efad856ed4fd3611f6c28e7df17962697cc4c',
    'bits/stdint.h':'da756261a2d5fcd7b64bcc323d91897c75a1f9b3883cf2dbf6d066454ae6f511',
    'limits.h':'d6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12',
    'features.h':'6d228e77b88b69f70f9157548b6ec673ffc6b998ce6035fbbee0caddb8442903',
    'bits/limits.h':'1cf68647701c5ccf850d6f092f1dbd1460c2b25931699b423cd3b6a98081885f',
}
headers = {}
for name, digest in pins.items():
    data = (root/'usr/include'/name).read_bytes()
    assert hashlib.sha256(data).hexdigest() == digest, name
    headers['sys/usr/include/'+name] = data

stdlib = b'''#define _POSIX_C_SOURCE 200809L
#define ANGLE(x) < x >
#define INTEGER stdint.h
#include ANGLE(INTEGER)
#include ANGLE(limits.h)
#if __STDC__ != 1 || __STDC_HOSTED__ != 1 || __STDC_VERSION__ != 201710L
#error C17 hosted
#endif
#if !defined(__LP64__) || !defined(__x86_64__) || __SIZEOF_LONG__ != 8
#error x86-64 LP64
#endif
#if CHAR_MAX != 127 || LONG_MAX != INT64_MAX || UINT64_C(255) << 4 != 4080
#error native constants
#endif
uint64_t high(void) { return UINT64_C(0x100000000); }
int limit(void) { return CHAR_MAX; }
'''
stdlib_files = {'unit.c':stdlib, **headers}
w, _ = full_pp('pinned-stdlib', stdlib_files, configure=True)
opts = dict(includeRoot='inc', sysroot='sys', targetProfile=profile)


def dependency_file(cwd, source, expected, flags, reference=False):
    obj = source[:-2]+'.o'
    tool = [*ref, *ref_dirs] if reference else [co, *cc_target, *cc_dirs]
    run([*tool, '-c', *flags, source], cwd)
    actual = (cwd/(source[:-2]+'.d')).read_bytes().replace(b'\\\n', b' ').split()
    assert actual == [(obj+':').encode(), *[name.encode() for name in expected]], actual


def obj_record(name, cwd, source, files, deps):
    artifact = name+'.o'
    (out/artifact).write_bytes((cwd/(source[:-2]+'.o')).read_bytes())
    manifest['objects'].append(dict(name=name, root=source, object=artifact,
        dependencies=deps, **inputs(files, **opts)))


for reference, dest in [(False, w), (True, files_at('pinned-stdlib-gcc', stdlib_files))]:
    dependency_file(dest, 'unit.c', ['unit.c'], ['-MMD'], reference)
    dependency_file(dest, 'unit.c', list(stdlib_files), ['-MD'], reference)
    (dest/'driver.c').write_text(
        'unsigned long high(void); int limit(void);\n'
        'int main(void){return high()!=0x100000000UL || limit()!=127;}\n')
    run([*ref, '-static', '-no-pie', 'driver.c', 'unit.o', '-o', 'check'], dest)
    run(['./check'], dest)
obj_record('pinned-stdlib', w, 'unit.c', stdlib_files, list(stdlib_files))

line_files = {'unit.c':br'''#include "nest.h"
#define N 200
#define L() __LINE__
#line N "virtual.c"
L() __FILE__ __DATE__ __TIME__
L(
)
''', 'nest.h':b'#line 800 "inside.h"\n__LINE__ __FILE__\n'}
full_pp('presumed-locations', line_files, configure=True,
        locations=((b'"virtual.c"', 'unit.c', 5, 5), (b'"inside.h"', 'nest.h', 2, 10)))

# Argument expansion sees the two argument positions before the
# replacement's __LINE__, so the main file is queried out of order.
# Surviving CRLFs and splices contribute separately to its physical line.
for label, newline in [('lf', b'\n'), ('crlf', b'\r\n')]:
    start = b'#define AT(a,b) a __LINE__ b __LINE__\n#include "nest.h"\n#line 400 "virtual.c"\n'
    start = start.replace(b'\n', newline)
    padding = (b'/* physically continued ??/'+newline+b'comment */'+newline)*290
    source = (start+padding+b'AT(__LINE__, __LINE__)'+newline+
              b'__LI??/'+newline+b'NE__ __FILE__'+newline)
    full_pp(f'presumed-index-{label}', {'unit.c': source, 'nest.h': line_files['nest.h']},
            configure=True)

project = {
    'a.c': b'#define ANS local/entry.h\n#define RAW(x) #x\n#define Q(x) RAW(x)\n'
           b'#include Q(ANS)\nint a(void){return LOCAL;}\n',
    'b.c': b'#define CHOOSE(x) <x>\n#include CHOOSE(same.h)\nint b(void){return USER;}\n',
    'c.c': b'#include <system.h>\nint c(void){return SYS;}\n',
    'other.c': b'int other(void){return 5;}\n',
    'local/entry.h': b'#ifndef ENTRY\n#define ENTRY\n#include "entry.h"\n#include "same.h"\n'
                     b'#define LOCAL VALUE\n#endif\n',
    'local/same.h': b'#pragma once\n#define VALUE 11\n',
    'inc/same.h': b'#pragma once\n#define USER 22\n',
    'sys/usr/include/system.h': b'#pragma once\n#include "same.h"\n',
    'sys/usr/include/same.h': b'#pragma once\n#define SYS 33\n',
    'same.h': b'#error root-level names never win these searches\n',
    'driver.c': b'int a(void);int b(void);int c(void);int other(void);\n'
                b'int main(int n,char **v){(void)v;return a()!=11+(n>1)||b()!=22+(n>2)||'
                b'c()!=33+(n>3)||other()!=5;}\n',
    'Makefile': b'check: a.o b.o c.o other.o driver.o\n\t$(REF) -static -no-pie $^ -o $@\n'
                b'driver.o: driver.c\n\t$(REF) -nostdinc -c -MD $< -o $@\n'
                b'%.o: %.c\n\t$(CC) -c -MD $< -o $@\n-include a.d b.d c.d other.d driver.d\n',
}
identities = {
    'a.c': ['a.c', 'local/entry.h', 'local/same.h'],
    'b.c': ['b.c', 'inc/same.h'],
    'c.c': ['c.c', 'sys/usr/include/system.h', 'sys/usr/include/same.h'],
    'other.c': ['other.c'], 'driver.c': ['driver.c'],
}
edits = [('local/same.h', 'a.c', b'11', b'12'), ('inc/same.h', 'b.c', b'22', b'23'),
         ('sys/usr/include/same.h', 'c.c', b'33', b'34')]
for reference in (False, True):
    dest = files_at('make-gcc' if reference else 'make-cozaic', project)
    tool = [*ref, *ref_dirs] if reference else [co, *cc_target, *cc_dirs]
    cmd = [make, '-rR', '--no-print-directory', 'check', 'CC='+shlex.join(map(str, tool)),
           'REF='+shlex.join(map(str, ref))]
    for relative in project:
        os.utime(dest/relative, (1700000000, 1700000000))
    run([*cmd, '-B'], dest)
    for source, deps in identities.items():
        dep = (dest/(source[:-2]+'.d')).read_bytes().replace(b'\\\n', b' ').split()
        if reference:
            # GCC can repeat a guarded self-include in .d. Make treats
            # it as one prerequisite. Cozaic records the path once.
            dep = list(dict.fromkeys(dep))
        assert dep == [(source[:-2]+'.o:').encode(), *[s.encode() for s in deps]], dep
    if not reference:
        for source in ('a.c', 'b.c', 'c.c'):
            obj_record('search-'+source[:1], dest, source,
                       {key: project[key] for key in identities[source]}, identities[source])
    run(['./check'], dest)
    run([*cmd, '-q'], dest)
    outputs = [dest/(s[:-2]+'.o') for s in identities]
    epoch = 1700000000
    edited_project = project.copy()
    for i, (header, source, before, after) in enumerate(edits, 1):
        for path in outputs+[dest/'check']:
            os.utime(path, (epoch, epoch))
        revised = project[header].replace(before, after)
        (dest/header).write_bytes(revised)
        os.utime(dest/header, (epoch+1, epoch+1))
        run([*cmd, '-q'], dest, 1)
        run(cmd, dest)
        assert {path.name for path in outputs if path.stat().st_mtime != epoch} == {source[:-2]+'.o'}
        run(['./check', *['changed']*i], dest)
        run([*cmd, '-q'], dest)
        if not reference:
            edited_project[header] = revised
            obj_record('edit-'+source[:1], dest, source,
                       {key: edited_project[key] for key in identities[source]}, identities[source])
        epoch += 2

def artifact_snapshot(path):
    s = path.stat()
    return path.read_bytes(), s.st_ino, s.st_mtime_ns

# The earlier accepted object and dependency bytes are stable.
legacy = {'unit.c':b'#include "part.h"\n#define SCALE(n) ((n)*K)\nint held(void){return SCALE(3);}\n',
          'part.h':b'#define K (7)\n'}
hold = files_at('unchanged', legacy)
run([old, '-c', '-MMD', 'unit.c', '-o', 'old.o', '-MT', 'unit.o'], hold)
run([co, '-c', '-MMD', 'unit.c'], hold)
assert all((hold/f'old.{ext}').read_bytes() == (hold/f'unit.{ext}').read_bytes() for ext in ('o','d'))
kept = [artifact_snapshot(hold/s) for s in ('unit.o', 'unit.d')]

for label, body, line, column, reason in [
    ('malformed-angle', b'#define N <same.h\n#include N\n', 2, 10,
     'expected one quoted or angle header name after macro expansion'),
    ('two-headers', b'#define N "a.h" "b.h"\n#include N\n', 2, 10,
     'expected one quoted or angle header name after macro expansion'),
    ('computed-escape', b'#define N "../escape.h"\n#include N\n', 2, 10,
     'include path must stay within the root source directory'),
    ('missing-everywhere', b'#define N "absent.h"\n#include N\n', 2, 1,
     'included file was not found'),
    ('predefine-redefinition', b'#define __LINE__ 17\n', 1, 9,
     'standard predefined macro cannot be redefined or undefined'),
    ('bad-arity', b'#define F(x) x\n#define OPEN F(\nOPEN 1, 2)\n', 3, 10,
     'too many function macro arguments'),
    ('conditional-depth', b'#if '+b'('*129+b'1'+b')'*129+b'\n#endif\n', 1, 133,
     'conditional expression nesting exceeds 128'),
    ('if-paste', b'#define P(a,b) a ## b\n#if 1 || P(+,/)\n#endif\n', 2, 10,
     'macro token paste must form exactly one preprocessing token'),
    ('pragma-operand', b'#define OP _Pragma\nOP(12)\n', 2, 1,
     '_Pragma requires one parenthesized string literal'),
    ('pragma-value', b'_Pragma("STDC FP_CONTRACT 1")\n', 1, 1,
     'STDC pragma requires ON, OFF, or DEFAULT'),
    ('error-directive', b'#define PAYLOAD replacement\n#error PAYLOAD must stay literal\n', 2, 2,
     '#error PAYLOAD must stay literal'),
    ('invalid-name-in-condition', b'#if defined(q\\u0061)\n#endif\n', 1, 13,
     'invalid extended identifier'),
]:
    (hold/'unit.c').write_bytes(body)
    r = run([co, *cc_target, *cc_dirs, '-c', '-MMD', 'unit.c'], hold, 1)
    assert r.stderr == f'unit.c:{line}:{column}: error: {reason}\n'.encode(), (label, r.stderr)
    assert [artifact_snapshot(hold/s) for s in ('unit.o', 'unit.d')] == kept
    manifest['rejects'].append(dict(name=label, diagnostic=dict(file='unit.c', line=line,
        column=column, reason=reason), **inputs({'unit.c':body}, **opts)))

# A bad project candidate must not turn into a sysroot lookup.
denied = files_at('provider-error', {'unit.c':b'#include <same.h>\n',
                  'sys/usr/include/same.h':b'int looks_valid;\n', 'inc/same.h/child':b''})
r = run([co, *cc_target, *cc_dirs, *pp, 'unit.c'], denied, 1)
assert b'inc/same.h' in r.stderr and b'not a regular file' in r.stderr

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print(f'PASS GCC 16.2 C17 tokens, {len(pins)} pinned files, Make 4.4.1 no-op and '
      f'{len(edits)} selective rebuilds per compiler, {len(manifest["rejects"])} held-output rejects')
