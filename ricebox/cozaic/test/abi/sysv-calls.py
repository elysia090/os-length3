#!/usr/bin/env python3
"""Verify the declared AMD64 C ABI with pinned GCC, GNU binutils and musl."""
import argparse
import json
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys

parser = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'reference-root', 'loader', 'results'):
    parser.add_argument('--' + option, type=Path, required=True)
args = parser.parse_args()
compiler, root, loader, results = (p.resolve() for p in
                                  (args.compiler, args.reference_root, args.loader, args.results))
results.mkdir(parents=True, exist_ok=True)
fixtures = Path(__file__).resolve().parents[1] / 'fixtures' / 'sysv-calls'
for fixture in fixtures.iterdir():
    shutil.copyfile(fixture, results / fixture.name)
gcc, ld, ar, readelf, objcopy = (root / 'usr/bin' / tool for tool in
                                ('gcc', 'ld', 'ar', 'readelf', 'objcopy'))
library = root / 'usr/lib'
reference = [gcc, '--sysroot=' + str(root),
             f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
             f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
environment = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
for variable in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH',
                 'COMPILER_PATH', 'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT',
                 'SUNPRO_DEPENDENCIES', 'LD_PRELOAD', 'LD_LIBRARY_PATH'):
    environment.pop(variable, None)
manifest = dict(compiler=str(compiler), linker=str(ld), archiver=str(ar),
                objects=[], preprocessed=[], rejects=[], links=[])
artifacts = {}


def run(argv, status=0):
    options = dict(environment, PATH='') if argv[0] == compiler else environment
    result = subprocess.run(argv, cwd=results, env=options, timeout=30, capture_output=True)
    assert result.returncode == status, (argv, result.returncode, result.stdout, result.stderr)
    return result.stdout, result.stderr


assert run([gcc, '-dumpfullversion'])[0] == b'16.2.0\n'
assert run([gcc, '-dumpmachine'])[0] == b'x86_64-alpine-linux-musl\n'
assert b'musl libc (x86_64)\nVersion 1.2.6\n' in run([loader], status=1)[1]
assert b'GNU ld' in run([ld, '--version'])[0]
assert b'GNU ar' in run([ar, '--version'])[0]

headers = ('usr/include/stdarg.h', 'usr/include/bits/alltypes.h')
for header in headers:
    path = results / 'root' / header
    path.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / header, path)


def gcc_object(source, name, *options):
    run([*reference, '-fPIC', *options, '-c', source, '-o', name])


def compile_object(source, name, *, tls_model=None, stdarg=False):
    options = []
    if stdarg:
        options.extend(('--sysroot', 'root'))
    if tls_model:
        options.append('-ftls-model=' + tls_model)
    object_name = name + '.o'
    run([compiler, '-c', '-MD', *options, source, '-o', object_name])
    deps = [source]
    if source.startswith('aggregate-sizes-'):
        deps.append('aggregate-sizes.h')
    if stdarg:
        deps.extend('root/' + header for header in headers)
    assert (results / (name + '.d')).read_text() == f'{object_name}: {" ".join(deps)}\n'
    files = [[path, (results / path).read_text()] for path in deps]
    manifest['objects'].append(dict(name=name, root=source, object=object_name, files=files,
                                   dependencies=deps, sysroot='root' if stdarg else None,
                                   tlsModel=tls_model))
    artifacts[name] = object_name


def link(name, objects, *, flags=(), head=(), tail=(), execute=None, archive=False, browser=True):
    inputs = [artifacts.get(obj, obj) for obj in objects]
    if archive:
        run([compiler, '--archive', ar, '-o', name, *inputs])
        assert run([ar, 't', name])[0].decode().splitlines() == inputs
    else:
        run([compiler, '--link', ld, *flags, '-o', name, *head, *inputs, *tail])
    if execute is not None:
        run([str(results / name), *[str(results / artifacts[arg]) if arg in artifacts else arg
                                     for arg in execute]])
    if browser:
        manifest['links'].append(dict(name=name, objects=objects, flags=flags, head=head, tail=tail,
                                      archive=archive, run=execute))
    artifacts[name] = name


static_head = tuple(str(library / f) for f in ('crt1.o', 'crti.o'))
static_tail = tuple(str(library / f) for f in ('libc.a', 'crtn.o'))
dynamic_head = tuple(str(library / f) for f in ('Scrt1.o', 'crti.o'))
dynamic_tail = (str(loader), str(library / 'crtn.o'))
pie = ('-pie', '--dynamic-linker', str(loader), '-rpath', '$ORIGIN', '--fatal-warnings')


def static_executable(name, objects, browser=True):
    link(name, objects, flags=('-static', '--fatal-warnings'), head=static_head,
         tail=static_tail, execute=[], browser=browser)


def generate_aggregate_cases():
    sizes = [*range(1, 17), 17, 24, 32, 63]
    header = []
    definition = ['#include "aggregate-sizes.h"']
    caller = ['#include "aggregate-sizes.h"', 'int main(void) {']
    for n in sizes:
        tag, name = f'Bytes{n}', f'item{n}'
        header += [f'struct {tag} {{ unsigned char bytes[{n}]; }};',
                   f'struct {tag} modify_{n}(struct {tag}, int);',
                   f'struct {tag} read_{n}(const struct {tag} *);']
        definition += [f'struct {tag} modify_{n}(struct {tag} a, int value) {{',
                       f'    a.bytes[{n-1}] += value; return a;', '}',
                       f'struct {tag} read_{n}(const struct {tag} *p) {{ return *p; }}']
        caller += [f'    struct {tag} {name} = {{ {{ 29 }} }};',
                   f'    {name} = modify_{n}(read_{n}(&{name}), {n});',
                   f'    if (sizeof {name} != {n} || {name}.bytes[{n-1}] != {30 if n==1 else n}) return {n};']
    caller += ['    return 0;', '}']
    for file, lines in [('aggregate-sizes.h', header), ('aggregate-sizes-definition.c', definition),
                        ('aggregate-sizes-caller.c', caller)]:
        (results / file).write_text('\n'.join(lines) + '\n')


generate_aggregate_cases()


def mixed_callers(group, *, stdarg=False):
    caller, definition = [f'{group}-{role}' for role in ('caller', 'definition')]
    for stem in (caller, definition):
        compile_object(stem + '.c', stem, stdarg=stdarg)
        gcc_object(stem + '.c', stem + '-gcc.o')
    static_executable(group + '-gcc-calls', [caller + '-gcc.o', definition])
    static_executable(group + '-cozaic-calls', [caller, definition + '-gcc.o'])
    static_executable(group + '-cozaic-both', [caller, definition])


for group in ('aggregate', 'aggregate-sizes', 'floating', 'variadic', 'identifier-list'):
    mixed_callers(group, stdarg=group == 'variadic')

compile_object('parameter-scope.c', 'parameter-scope')
gcc_object('parameter-scope.c', 'parameter-scope-gcc.o')
static_executable('c17-parameter-scope', ['parameter-scope'])
static_executable('gcc-parameter-scope', ['parameter-scope-gcc.o'], browser=False)

compile_object('assembly-caller.c', 'assembly-caller')
gcc_object('assembly-probe.S', 'assembly-probe.o')
gcc_object('assembly-caller.c', 'assembly-caller-gcc.o')
static_executable('assembly-cozaic', ['assembly-caller', 'assembly-probe.o'])
static_executable('assembly-gcc', ['assembly-caller-gcc.o', 'assembly-probe.o'], browser=False)

compile_object('floating-constants.c', 'floating-constants')
def check_real_data(name):
    gcc_object(name + '.c', name + '-gcc.o')
    for source in (name, name + '-gcc'):
        run([objcopy, '-j', '.data', '-O', 'binary', source + '.o', source + '.bin'])
    assert (results / (name + '.bin')).read_bytes() == (results / (name + '-gcc.bin')).read_bytes()


check_real_data('floating-constants')

rng = random.Random(246)
literal_rows = ['struct Row { long double extended; double wide; float narrow; };',
                'struct Row rows[] = {']
for _ in range(96):
    literals = []
    for limit, suffix in [(4949, 'L'), (324, ''), (45, 'f')]:
        digits = str(rng.randrange(1, 10)) + '.' + str(rng.randrange(10**32)).zfill(32)
        exponent = rng.randrange(-limit, limit if suffix == 'L' else limit - 17)
        literals.append(f'{digits}e{exponent:+}{suffix}')
    literal_rows.append('    {' + ', '.join(literals) + '},')
literal_rows.append('};')
(results / 'floating-literals.c').write_text('\n'.join(literal_rows) + '\n')
compile_object('floating-literals.c', 'floating-literals')
check_real_data('floating-literals')

# 2^-16446 is halfway between zero and the smallest binary80 subnormal.
# The decimal neighbors distinguish nearest-even rounding from truncation.
if hasattr(sys, 'set_int_max_str_digits'):
    sys.set_int_max_str_digits(0)
midpoint = 5**16446
literals = (midpoint - 1, midpoint, midpoint + 1, 3 * midpoint, 3 * midpoint + 1)
(results / 'binary80-midpoints.c').write_text(
    'long double midpoints[] = {\n' + ''.join(f'{n}e-16446L,\n' for n in literals) + '};\n')
compile_object('binary80-midpoints.c', 'binary80-midpoints')
check_real_data('binary80-midpoints')

models = {
    'global-dynamic': ('TLSGD',),
    'local-dynamic': ('TLSLD', 'DTPOFF32'),
    'initial-exec': ('GOTTPOFF',),
    'local-exec': ('TPOFF32',),
}
gcc_object('tls-thread-driver.c', 'tls-thread-gcc.o', '-pthread')
gcc_object('tls-loader-driver.c', 'tls-loader-gcc.o', '-pthread')
for model, relocs in models.items():
    definition, caller = 'tls-definition-' + model, 'tls-caller-' + model
    compile_object('tls-definition.c', definition, tls_model=model)
    compile_object('tls-caller.c', caller, tls_model=model)
    gcc_object('tls-definition.c', definition + '-gcc.o', '-ftls-model=' + model)
    gcc_object('tls-caller.c', caller + '-gcc.o', '-ftls-model=' + model)
    sections = run([readelf, '-SW', definition + '.o'])[0]
    symbols = run([readelf, '-sW', definition + '.o'])[0]
    relocations = run([readelf, '-rW', definition + '.o'])[0]
    assert re.search(rb'\.tdata\s+PROGBITS.+\bWAT\b', sections)
    assert re.search(rb'\.tbss\s+NOBITS.+\bWAT\b', sections)
    assert re.search(rb'\bTLS\s+GLOBAL\s+DEFAULT\s+\d+\s+counter\n', symbols)
    assert re.search(rb'\bTLS\s+LOCAL\s+DEFAULT\s+\d+\s+bias\n', symbols)
    assert b'.rela.tdata' in relocations and b'R_X86_64_64' in relocations
    for relocation in relocs:
        assert (b'R_X86_64_' + relocation.encode()) in relocations
    assert (b'__tls_get_addr' in relocations) == model.endswith('-dynamic')
    archive = f'libtls-{model}.a'
    link(archive, [definition], archive=True)
    static_executable('static-' + model, [caller, archive])
    static_executable('gcc-calls-' + model, [caller + '-gcc.o', archive])
    static_executable('cozaic-calls-' + model, [caller, definition + '-gcc.o'])
    static_executable('threads-static-' + model, ['tls-thread-gcc.o', archive])

for model in list(models)[:3]:
    definition = 'tls-definition-' + model
    shared = f'libtls-{model}.so'
    link(shared, [definition], flags=('-shared', '--soname', shared, '--no-undefined'), tail=(str(loader),))
    link('pie-' + model, ['tls-caller-global-dynamic', shared], flags=pie,
         head=dynamic_head, tail=dynamic_tail, execute=[])
    link('threads-pie-' + model, ['tls-thread-gcc.o', shared], flags=pie,
         head=dynamic_head, tail=dynamic_tail, execute=[])
    if model.endswith('-dynamic'):
        link('load-' + model, ['tls-loader-gcc.o'], flags=pie, head=dynamic_head,
             tail=dynamic_tail, execute=[shared])

compile_object('tls-definition.c', 'tls-default')
assert (results / 'tls-default.o').read_bytes() == (results / 'tls-definition-global-dynamic.o').read_bytes()

# A loader search list may end in a directory spelling, not a file leaf.
runpath = '$ORIGIN/../lib:$ORIGIN/'
link('runpath.so', ['floating-definition'], flags=('-shared', '-rpath', runpath))
assert f'[{runpath}]'.encode() in run([readelf, '-dW', 'runpath.so'])[0]

link('aggregate-linked.o', ['aggregate-caller', 'aggregate-definition'], flags=('-r',))
static_executable('relocatable-consumer', ['aggregate-linked.o'])

for name, source, reason in [
    ('remainder', 'float f(float x){return x%2;}\n', 'operator requires integer operands'),
    ('real-syntax', 'double f(void){return 0x1.0;}\n', 'invalid floating constant spelling'),
    ('variadic-arity', 'int f(int,...); int g(void){return f();}\n', 'wrong number of call arguments'),
    ('variadic-prototype', 'int f(int,...); int f(int);\n', 'conflicting parameter type'),
    ('identifier-list-no-body', 'int f(int_unused);\n',
     'identifier lists require a function definition'),
    ('identifier-list-missing-type', 'int f(x) { return x; }\n',
     'identifier-list parameter needs a declaration'),
    ('identifier-list-stray', 'int f(x) int y; { return 0; }\n',
     'declaration does not name an identifier-list parameter'),
    ('identifier-list-prototype', 'int f(long); int f(x) short x; {return x;}\n',
     'conflicting function declaration'),
    ('fixed-va-start', 'int f(int x){__builtin_va_list a;__builtin_va_start(a,x);return x;}\n',
     'va_start requires the last named parameter of a variadic function'),
    ('file-tls-mismatch', '_Thread_local int x; extern int x;\n', 'conflicting scalar data type'),
    ('block-tls-storage', 'int f(void){_Thread_local int x;return x;}\n',
     'block _Thread_local requires static or extern'),
    ('static-tls-address', '_Thread_local int x;static int *p=&x;\n',
     'expected an address constant initializer'),
]:
    file = f'{name}.c'
    (results / file).write_text(source)
    _, err = run([compiler, '-c', file], status=1)
    match = re.fullmatch(rb'([^:]+):(\d+):(\d+): error: ([^\n]+)\n', err)
    assert match and match[4].decode() == reason, (name, err)
    run([*reference, '-c', file, '-o', 'rejected.o'], status=1)
    manifest['rejects'].append(dict(name=name, root=file, files=[[file, source]],
                                    diagnostic=dict(file=file, line=int(match[2]), column=int(match[3]), reason=reason)))

old = (results / 'relocatable-consumer').read_bytes()
run([compiler, '--link', ld, '-static', '-o', 'relocatable-consumer', 'no-such.o'], status=1)
assert (results / 'relocatable-consumer').read_bytes() == old
archive = results / 'libtls-local-exec.a'
old = archive.read_bytes()
run([compiler, '--archive', ar, '-o', archive.name, 'no-such.o'], status=1)
assert archive.read_bytes() == old
run([compiler, '--archive', ar, '-o', 'aggregate-caller.o', 'aggregate-caller.o'], status=1)
assert not list(results.glob('.cozaic-*.link'))

for group in manifest['objects'] + manifest['rejects']:
    for flag in ('sysroot', 'tlsModel'):
        if group.get(flag) is None:
            group.pop(flag, None)
(results / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
print(f'PASS {len(manifest["objects"])} GCC/Cozaic objects, 20 record widths, 293 floating literals, '
      'assembly register/stack witnesses and all four TLS models')
print(f'PASS {len(manifest["links"])} explicit CRT, loader, linker and archive steps, '
      f'{len(manifest["rejects"])} C17 diagnostics and failed-output rollback')
