#!/usr/bin/env python3
"""Run complex ABI, type-generic math, and atomic operations on x86-64 musl."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'reference-root', 'results'):
    parser.add_argument('--' + option, type=Path, required=True)
args = parser.parse_args()
compiler, root, out = (p.resolve() for p in (args.compiler, args.reference_root, args.results))
out.mkdir(parents=True, exist_ok=True)
fixtures = Path(__file__).resolve().parents[1] / 'fixtures' / 'numeric-facilities'
for source in fixtures.iterdir():
    shutil.copyfile(source, out / source.name)
if not (out / 'sysroot/usr/include').is_dir():
    shutil.copytree(root / 'usr/include', out / 'sysroot/usr/include', symlinks=True)

profile = 'x86_64-linux-musl'
cozaic = [compiler, '--target=' + profile, '--sysroot=sysroot']
gcc = [root / 'usr/bin/gcc', '--sysroot=' + str(root),
       f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
linker = root / 'usr/bin/ld'
environment = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
for key in ('CPATH', 'C_INCLUDE_PATH', 'LIBRARY_PATH', 'COMPILER_PATH', 'GCC_EXEC_PREFIX', 'LD_PRELOAD', 'LD_LIBRARY_PATH'):
    environment.pop(key, None)
manifest = dict(compiler=str(compiler), linker=str(linker), objects=[], preprocessed=[], rejects=[], links=[])


def run(argv, status=0):
    env = dict(environment, PATH='') if argv[0] == compiler else environment
    result = subprocess.run(argv, cwd=out, env=env, capture_output=True, timeout=30)
    assert result.returncode == status, (argv, result.returncode, result.stdout, result.stderr)
    return result


assert run([*gcc, '-dumpfullversion']).stdout.strip() == b'16.2.0'
libgcc = run([*gcc, '-print-libgcc-file-name']).stdout.decode().strip()
library = root / 'usr/lib'
crt = [str(library / name) for name in ('crt1.o', 'crti.o')]
tail = ['--start-group', str(library / 'libc.a'), libgcc, '--end-group', str(library / 'crtn.o')]
runtime = str(compiler.with_name('cozaic-atomics.o'))


def object_file(name, *, oracle=True):
    source, obj = name + '.c', name + '.o'
    run([*cozaic, '-c', '-MD', source, '-o', obj])
    deps = (out / (name + '.d')).read_text().split(': ', 1)[1].split()
    assert deps[0] == source
    contents = [[file, (out / file).read_text()] for file in deps]
    manifest['objects'].append(dict(name=name, root=source, object=obj, dependencies=deps, files=contents,
                                   targetProfile=profile, sysroot='sysroot'))
    if oracle:
        run([*gcc, '-c', source, '-o', name + '-gcc.o'])


def executable(name, objects, *, support=(), browser=True):
    flags = ['-static', '--fatal-warnings']
    inputs = [obj if obj.endswith('.o') else obj + '.o' for obj in objects]
    run([compiler, '--link', linker, *flags, '-o', name, *crt, *inputs, *support, *tail])
    run([out / name])
    if browser:
        manifest['links'].append(dict(name=name, objects=objects, flags=flags, head=crt,
                                      tail=[*support, *tail], run=[]))


for name in ('complex-caller', 'complex-definition', 'type-generic-math', 'atomic-scalar',
             'atomic-aggregate', 'atomic-aggregate-peer', 'floating-environment'):
    object_file(name, oracle=name != 'atomic-aggregate')
executable('complex-cozaic', ['complex-caller', 'complex-definition'])
executable('complex-gcc-caller', ['complex-caller-gcc.o', 'complex-definition'])
executable('complex-gcc-definition', ['complex-caller', 'complex-definition-gcc.o'])
executable('complex-gcc', ['complex-caller-gcc.o', 'complex-definition-gcc.o'], browser=False)
executable('type-generic-math-cozaic', ['type-generic-math'])
executable('type-generic-math-gcc', ['type-generic-math-gcc.o'], browser=False)
executable('atomic-scalar-cozaic', ['atomic-scalar'])
executable('atomic-scalar-gcc', ['atomic-scalar-gcc.o'], browser=False)
executable('atomic-aggregate-cozaic', ['atomic-aggregate', 'atomic-aggregate-peer'], support=[runtime])
executable('atomic-aggregate-gcc-peer', ['atomic-aggregate', 'atomic-aggregate-peer-gcc.o'], support=[runtime])
executable('floating-environment-cozaic', ['floating-environment'])
executable('floating-environment-gcc', ['floating-environment-gcc.o'], browser=False)

headers = re.findall(r'^#include <([^>]+)>', (out / 'hosted-library.c').read_text(), re.MULTILINE)
assert len(set(headers)) == 29, headers
object_file('hosted-library')
executable('hosted-library-cozaic', ['hosted-library'])
executable('hosted-library-gcc', ['hosted-library-gcc.o'], browser=False)

for name, source, reason in (
    ('ordered-complex', 'int f(double _Complex z) { return z > 0; }\n',
     'ordered comparison requires real operands'),
    ('atomic-qualified-type', '_Atomic(const int) value;\n',
     '_Atomic type specifier requires an unqualified type'),
    ('atomic-array-type', '_Atomic(int[3]) value;\n',
     '_Atomic requires a non-array object type'),
    ('atomic-bit-field', 'struct S { _Atomic int value: 2; };\n',
     'invalid bit-field type or width'),
    ('atomic-pointer-compatibility', '_Atomic int value; int *p = &value;\n',
     'incompatible pointer value'),
):
    file = name + '.c'
    (out / file).write_text(source)
    result = run([*cozaic, '-c', file], status=1)
    message = re.fullmatch(rb'([^:]+):(\d+):(\d+): error: ([^\n]+)\n', result.stderr)
    assert message and message[4].decode() == reason, (name, result.stderr)
    run([*gcc, '-c', file, '-o', 'rejected.o'], status=1)
    manifest['rejects'].append(dict(name=name, root=file, files=[[file, source]],
                                    targetProfile=profile, sysroot='sysroot',
                                    diagnostic=dict(file=file, line=int(message[2]), column=int(message[3]), reason=reason)))

(out / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
print(f'PASS {len(headers)} hosted C17 headers, mixed GCC complex ABI, type-generic dispatch, '
      f'lock-free and aggregate atomics, {len(manifest["links"])} link plans, and {len(manifest["rejects"])} diagnostics')
