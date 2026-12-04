#!/usr/bin/env python3
"""Check record layout, object lifetimes and execution against pinned GCC."""
import argparse
import json
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'reference-root', 'results'):
    parser.add_argument('--' + option, type=Path, required=True)
args = parser.parse_args()
compiler, root, results = (p.resolve() for p in (args.compiler, args.reference_root, args.results))
results.mkdir(parents=True, exist_ok=True)
fixtures = Path(__file__).resolve().with_suffix('')
gcc = root / 'usr/bin/gcc'
reference = [gcc, '--sysroot=' + str(root),
             f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
             f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
env = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH', 'COMPILER_PATH',
            'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
manifest = dict(objects=[], preprocessed=[], rejects=[])


def run(argv, cwd=results, status=0):
    settings = dict(env, PATH='') if argv[0] == compiler else env
    process = subprocess.run(argv, cwd=cwd, env=settings, timeout=30, capture_output=True)
    assert process.returncode == status, (argv, process.returncode, process.stdout, process.stderr)
    return process


def check_mixed(folder, names, driver):
    run([*reference, '-c', driver, '-o', 'driver.o'], folder)
    for variants in (('', '-gcc'), ('-gcc', ''), ('', ''), ('-gcc', '-gcc')):
        objects = [name + variant + '.o' for name, variant in zip(names, variants, strict=True)]
        for link in (('-static', '-no-pie'), ('-pie', '-Wl,--fatal-warnings')):
            run([*reference, *link, 'driver.o', *objects, '-o', 'checked'], folder)
            run(['./checked'], folder)


assert run([gcc, '-dumpfullversion']).stdout == b'16.2.0\n'
assert run([gcc, '-dumpmachine']).stdout == b'x86_64-alpine-linux-musl\n'
case = results / 'packets'
case.mkdir(exist_ok=True)
sources = ('packet_storage', 'statement_execution')
files = {name: (fixtures / name).read_text(encoding='ascii')
         for name in ('packet.h', 'packet_driver.c', *(source + '.c' for source in sources))}
for name, text in files.items():
    (case / name).write_text(text, encoding='ascii')
for name in sources:
    source, artifact = name + '.c', name + '.o'
    run([compiler, '-c', '-MMD', source], case)
    run([*reference, '-c', source, '-o', name + '-gcc.o'], case)
    (results / artifact).write_bytes((case / artifact).read_bytes())
    dependencies = [source, 'packet.h']
    assert (case / (name + '.d')).read_text() == f"{artifact}: {' '.join(dependencies)}\n"
    manifest['objects'].append(dict(name=name, root=source, object=artifact,
                                   dependencies=dependencies, files=[[key, files[key]] for key in dependencies]))
check_mixed(case, sources, 'packet_driver.c')
readelf = root / 'usr/bin/readelf'
relocs = run([readelf, '-rW', 'packet_storage.o'], case).stdout
static_relocs = relocs.split(b"Relocation section '.rela.data'")[1]
assert b"'.rela.data.rel.ro'" in static_relocs and b'R_X86_64_64' in static_relocs
assert b'step_value' not in static_relocs  # The union now holds the alternate member.
symbols = run([readelf, '-sW', 'packet_storage.o'], case).stdout.splitlines()
dispatch = [line.split() for line in symbols if line.endswith(b' dispatch_code')]
assert len(dispatch) == 1 and dispatch[0][-2] == b'UND'

# Compile every positive width for each admitted integer bit-field base.
# GCC owns the memory and selects the host-side size, alignment and offset.
bit_bases = (
    ('_Bool', 1, False), ('char', 8, True),
    ('signed char', 8, True), ('unsigned char', 8, False),
    ('short', 16, True), ('unsigned short', 16, False),
    ('int', 32, True), ('unsigned int', 32, False),
    ('long', 64, True), ('unsigned long', 64, False),
    ('long long', 64, True), ('unsigned long long', 64, False),
    ('enum Positive', 32, False), ('enum Negative', 32, True),
)
widths = [(base, width, signed) for base, bits, signed in bit_bases for width in range(1, bits + 1)]


def integer(value):
    return f'(-{-value - 1}LL-1LL)' if value < 0 else f'{value}ULL'


for start in range(0, len(widths), 64):
    name = f'bit-widths-{start//64}'
    folder = results / name
    folder.mkdir(exist_ok=True)
    header = ['enum Positive { NONNEGATIVE=0, ONE=1 };',
              'enum Negative { MINUS=-1, ZERO=0 };']
    lowering = ['#include "fields.h"']
    driver = ['#include <stddef.h>', '#include "fields.h"', 'int main(void) {']
    for index, (base, width, signed) in enumerate(widths[start:start+64]):
        record = f'Field{index}'
        old = -(1 << (width-1)) if signed else (1 << width)-1
        new = (1 << (width-1))-1 if signed else old >> 1
        header.append(f'struct {record} {{ unsigned char head; unsigned lead:3; '
                      f'{base} value:{width}; unsigned last:2; unsigned char tail; }};')
        header.append(f'unsigned long write_{index}(struct {record} *p);')
        lowering.extend((f'unsigned long write_{index}(struct {record} *p){{',
                         f'if((unsigned long long)p->value!=(unsigned long long){integer(old)})return 0;',
                         f'p->value=({base}){integer(new)};',
                         'return sizeof *p*100UL + _Alignof(struct ' + record + ')*10UL + '
                         f'__builtin_offsetof(struct {record},tail);}}'))
        driver.extend((f'struct {record} r{index}={{87,5,({base}){integer(old)},3,29}};',
                       f'if(write_{index}(&r{index})!=sizeof r{index}*100UL+_Alignof(struct {record})*10UL+'
                       f'offsetof(struct {record},tail) || r{index}.head!=87 || r{index}.lead!=5 || '
                       f'r{index}.last!=3 || r{index}.tail!=29 || '
                       f'(unsigned long long)r{index}.value!=(unsigned long long){integer(new)}) return {index+1};'))
    driver.append('return 0;}')
    entries = [['fields.c', '\n'.join(lowering) + '\n'], ['fields.h', '\n'.join(header) + '\n']]
    for path, content in entries + [['driver.c', '\n'.join(driver) + '\n']]:
        (folder / path).write_text(content, encoding='ascii')
    run([compiler, '-c', '-MMD', 'fields.c'], folder)
    run([*reference, '-c', 'fields.c', '-o', 'gcc.o'], folder)
    for artifact in ('fields.o', 'gcc.o'):
        run([*reference, '-static', '-no-pie', 'driver.c', artifact, '-o', 'checked'], folder)
        run(['./checked'], folder)
    assert (folder / 'fields.d').read_text() == 'fields.o: fields.c fields.h\n'
    artifact = name + '.o'
    (results / artifact).write_bytes((folder / 'fields.o').read_bytes())
    manifest['objects'].append(dict(name=name, root='fields.c', object=artifact,
                                    dependencies=['fields.c', 'fields.h'], files=entries))
print(f'PASS all {len(widths)} positive bit-field widths using independent GCC objects')

for name, source, reason in (
    ('address-of-bit-field', 'struct S {unsigned a:4;}; void f(struct S *p){ (void)@&p->a; }',
     'cannot take the address of a bit-field'),
    ('sizeof-bit-field', 'struct S {int a:4;}; int f(struct S *p){return @sizeof p->a;}',
     'sizeof cannot be applied to a bit-field'),
    ('zero-bit-field', 'struct S {int @name:0;};',
     'invalid bit-field type or width'),
    ('recursive-member', 'struct S {struct S @inner;};',
     'record member requires a complete object type'),
    ('flexible-not-last', 'struct F {int n; int items[]; int @after;};',
     'flexible array must be the last member'),
    ('write-const-member', 'struct S {const int key;}; void f(struct S *p){p->key=1@;}',
     'assignment needs a writable lvalue'),
    ('goto-into-vla', 'int f(int n){goto @inner; int items[n]; inner: return sizeof items;}',
     'jump enters a variably modified scope'),
    ('case-into-vla', 'int f(int n){switch(n){int items[n]; @case 1:return sizeof items;}return 0;}',
     'switch label enters a variably modified scope'),
    ('vla-initializer', 'int f(int n){int @items[n]={0};return items[0];}',
     'variable length array cannot have an initializer'),
    ('duplicate-switch', 'int f(int n){switch(n){case 0:return 1; @case 0u:return 2;}return 0;}',
     'duplicate case value'),
    ('undefined-goto', 'int f(void){goto @missing;return 0;}',
     'undefined goto label'),
    ('duplicate-generic', 'int f(int n){return _Generic(n,int:1,@signed:2);}',
     'compatible duplicate generic association'),
    ('register-address', 'int f(void){register int n=1;return @&n!=0;}',
     'cannot take the address of a register object'),
    ('weaken-alignment', '_Alignas(1) long @value;',
     'alignment would weaken the object type'),
):
    site = source.index('@') + 1
    content = source.replace('@', '') + '\n'
    directory = results / name
    directory.mkdir(exist_ok=True)
    (directory / 'unit.c').write_text('#include "constraint.h"\n')
    (directory / 'constraint.h').write_text(content)
    (directory / 'unit.o').write_bytes(b'owned object')
    (directory / 'unit.d').write_bytes(b'owned dependencies')
    result = run([compiler, '-c', '-MMD', 'unit.c'], directory, 1)
    diagnostic = dict(file='constraint.h', line=1, column=site, reason=reason)
    assert result.stderr == f'constraint.h:1:{site}: error: {reason}\n'.encode(), (name, result.stderr)
    assert (directory / 'unit.o').read_bytes() == b'owned object'
    assert (directory / 'unit.d').read_bytes() == b'owned dependencies'
    run([*reference, '-c', 'unit.c', '-o', 'bad.o'], directory, 1)
    manifest['rejects'].append(dict(name=name, files=[['unit.c', '#include "constraint.h"\n'],
                                                     ['constraint.h', content]], diagnostic=diagnostic))

(results / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
print('PASS independent record layout and lifetimes, static and PIE links in both directions, 64 execution inputs')
print(f'PASS {len(manifest["rejects"])} constraint diagnostics and retained outputs')
