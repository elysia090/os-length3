#!/usr/bin/env python3
"""Check C17 memory and callbacks against pinned GCC and record Worker artifacts."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for option in ('compiler', 'reference-root', 'results'):
    parser.add_argument('--' + option, type=Path, required=True)
args = parser.parse_args()
compiler, root, results = map(Path.resolve, (args.compiler, args.reference_root, args.results))
results.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent
reference = root / 'usr/bin/gcc'
gcc = [reference, '--sysroot=' + str(root),
       f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
env = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH', 'COMPILER_PATH',
            'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
manifest = dict(objects=[], preprocessed=[], rejects=[])


def run(command, cwd=results, status=0):
    settings = dict(env, PATH='') if command[0] == compiler else env
    process = subprocess.run(command, cwd=cwd, env=settings, timeout=30, capture_output=True)
    assert process.returncode == status, (command, process.returncode, process.stdout, process.stderr)
    return process


def write_case(name, files):
    directory = results / name
    directory.mkdir(exist_ok=True)
    for path, data in files.items():
        (directory / path).write_bytes(data)
    return directory


def compile_unit(directory, case, source, files, deps):
    name = source.removesuffix('.c')
    run([compiler, '-c', '-MMD', source], directory)
    run([*gcc, '-c', source, '-o', name + '-gcc.o'], directory)
    artifact = case + '-' + name + '.o'
    (results / artifact).write_bytes((directory / (name + '.o')).read_bytes())
    expected = (name + '.o: ' + ' '.join(deps) + '\n').encode()
    assert (directory / (name + '.d')).read_bytes() == expected
    manifest['objects'].append(dict(name=case + '-' + name, root=source, object=artifact,
        dependencies=deps, files=[[key, files[key].decode('ascii')] for key in deps]))


def mix(directory, sources, driver):
    # Compile the driver independently. Rotate the client and definition
    # owners, then run both pure compiler combinations as controls.
    run([*gcc, '-c', driver, '-o', 'driver-gcc.o'], directory)
    for variants in (('', '-gcc'), ('-gcc', ''), ('', ''), ('-gcc', '-gcc')):
        objects = [name + variant + '.o' for name, variant in zip(sources, variants, strict=True)]
        run([*gcc, '-static', '-no-pie', *objects, 'driver-gcc.o', '-o', 'check'], directory)
        run(['./check'], directory)


assert run([reference, '-dumpfullversion']).stdout == b'16.2.0\n'
assert run([reference, '-dumpmachine']).stdout == b'x86_64-alpine-linux-musl\n'
word = (here.parents[2] / 'toolchain/word.h').read_bytes()
assert hashlib.sha256(word).hexdigest() == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
fixtures = here / 'ordinary_memory'
files = {path.name: path.read_bytes() for path in fixtures.iterdir() if path.is_file()}
files['word.h'] = word
records = write_case('records', files)
compile_unit(records, 'records', 'record_reader.c', files, ['record_reader.c', 'record_reader.h', 'word.h'])
compile_unit(records, 'records', 'record_consumers.c', files, ['record_consumers.c', 'record_reader.h'])
mix(records, ('record_reader', 'record_consumers'), 'record_driver.c')
relocations = run([root / 'usr/bin/readelf', '-rW', 'record_consumers.o'], records).stdout
assert b"'.rela.data.rel.ro'" in relocations and relocations.count(b'R_X86_64_64') == 2
assert b'tally + 0' in relocations and b'stop_at_hash + 0' in relocations

storage = write_case('storage', {key: files[key] for key in ('memory_model.c', 'memory_driver.c')})
compile_unit(storage, 'storage', 'memory_model.c', files, ['memory_model.c'])
for object_file in ('memory_model.o', 'memory_model-gcc.o'):
    for link_options in (['-static', '-no-pie'], ['-pie', '-Wl,--fatal-warnings']):
        run([*gcc, *link_options, 'memory_driver.c', object_file, '-o', 'check'], storage)
        run(['./check'], storage)
sections = run([root / 'usr/bin/readelf', '-SW', 'memory_model.o'], storage).stdout
assert b'.rela.data ' in sections and b'.rela.data.rel.ro ' in sections
assert b'.data.rel.ro ' in sections

prototype = write_case('prototypes', {key: files[key] for key in ('prototype_scope.c', 'prototype_driver.c')})
compile_unit(prototype, 'prototypes', 'prototype_scope.c', files, ['prototype_scope.c'])
for object_file in ('prototype_scope.o', 'prototype_scope-gcc.o'):
    run([*gcc, '-static', '-no-pie', 'prototype_driver.c', object_file, '-o', 'check'], prototype)
    run(['./check'], prototype)

scalar_types = ['_Bool', 'char', 'signed char', 'unsigned char', 'short', 'unsigned short',
                'int', 'unsigned int', 'long', 'unsigned long', 'long long', 'unsigned long long', 'enum Cell']
slots = ['enum Cell { EMPTY, INITIAL, UPDATED };', 'int widths(void) {']
for index, kind in enumerate(scalar_types):
    new = 0 if kind == '_Bool' else 42
    slots.append(f'''
    {{
        typedef {kind} Item;
        Item values[] = {{1, 1, 1}};
        Item *base = values, *cursor = base;
        Item **home = &cursor;
        (*(++cursor)) = (Item){new};
        Item *old = (*home)++;
        if (old != 1 + values || cursor != &values[2] || old[0] != (Item){new} ||
            old[-1] != (Item)1 || *cursor != (Item)1 || base - cursor != -2 ||
            old >= cursor || !(cursor > base)) return {index+1};
        *home -= 2;
        cursor += (unsigned short)2;
        const volatile Item *view = cursor;
        void *box = &values[2];
        if (cursor != box || view != cursor || sizeof *view != sizeof(Item) ||
            (unsigned long)cursor != (unsigned long)&values[2]) return {index+20};
    }}
''')
slots += ['return 0;}']
width_files = {'widths.c': ('\n'.join(slots) + '\n').encode(),
               'driver.c': b'int widths(void); int main(void) { return widths(); }\n'}
widths = write_case('pointee-widths', width_files)
compile_unit(widths, 'pointee-widths', 'widths.c', width_files, ['widths.c'])
for object_file in ('widths.o', 'widths-gcc.o'):
    run([*gcc, '-static', '-no-pie', 'driver.c', object_file, '-o', 'check'], widths)
    run(['./check'], widths)

# The definition and the caller independently exercise every fixed
# arity. Pointer arguments carry real addresses and narrow integer
# arguments include the high bit. Python computes each expected value.
types = ['signed char', 'unsigned short', 'long', 'const int *', 'unsigned long long',
         '_Bool', 'unsigned char', 'long long', 'const unsigned short *', 'unsigned int',
         'int', 'unsigned long', 'const char *', 'short', 'long', 'unsigned long long']
passed = [-125, 64001, -12345678987, -11, 0xe123456789abcdef, 1, 239, -281474976710657,
          64421, 0xfdcb3210, -12567, 0x900000001, -21, -31000, 0x800000023, 0xfedcba9873210554]
declarations = []
providers = ['#include "callbacks.h"']
callers = ['#include "callbacks.h"']
driver = ['#include "callbacks.h"', 'int main(void) {']
mask = (1 << 64) - 1
for count in range(17):
    signature = ', '.join(types[:count]) or 'void'
    named = ', '.join(f'{kind} a{i}' for i, kind in enumerate(types[:count])) or 'void'
    declarations += [f'typedef unsigned long long Callback_{count}({signature});',
                     f'Callback_{count} *choose_{count}(int);',
                     f'unsigned long long invoke_{count}(void);']
    terms = [f'(unsigned long long){"*" if "*" in kind else ""}a{i} * {i+3}ULL'
             for i, kind in enumerate(types[:count])]
    formula = ' + '.join([f'{count}ULL', *terms])
    providers += [f'static unsigned long long result_{count}({named}) {{return {formula};}}',
                  f'Callback_{count} *choose_{count}(int yes) {{return yes ? &result_{count} : 0;}}']
    initializers = []
    actual = []
    for i, (kind, value) in enumerate(zip(types[:count], passed, strict=False)):
        bits = f'0x{value & mask:x}ULL'
        if '*' in kind:
            initializers.append(f'{kind.removesuffix(" *")} cell{i} = {bits};')
            actual.append(f'&cell{i}')
        else:
            actual.append(f'({kind}){bits}')
    callers.append(f'unsigned long long invoke_{count}(void){{'
                   f'{" ".join(initializers)}return (*choose_{count}(1))({", ".join(actual)});}}')
    expected = (count + sum((i + 3) * value for i, value in enumerate(passed[:count]))) & mask
    driver.append(f'if (invoke_{count}()!=0x{expected:x}ULL || choose_{count}(0)) return {count+1};')
driver.append('return 0;}')
callback_files = {name: ('\n'.join(lines) + '\n').encode() for name, lines in
                  [('callbacks.h', declarations), ('providers.c', providers),
                   ('callers.c', callers), ('driver.c', driver)]}
callbacks = write_case('fixed-callbacks', callback_files)
for source in ('providers.c', 'callers.c'):
    compile_unit(callbacks, 'fixed-callbacks', source, callback_files, [source, 'callbacks.h'])
mix(callbacks, ('providers', 'callers'), 'driver.c')

for name, marked, reason in (
    ('const-referent', 'int f(void){int x; const int *p=&x; *p=1@; return x;}',
     'assignment needs a writable lvalue'),
    ('const-home', 'int f(void){int x; int *const p=&x; p=0@; return x;}',
     'assignment needs a writable lvalue'),
    ('void-dereference', 'int f(void){void *p=0; return @*p;}',
     'void indirection has no integer value'),
    ('nested-qualifier', 'int f(void){int *p=0; const int **q=&p@; return !q;}',
     'incompatible pointer value'),
    ('callback-result', 'int d(int); int f(void){long (*p)(int)=d@; return !p;}',
     'incompatible pointer value'),
    ('callback-arity', 'int f(int); int g(void){int (*p)(int)=f; return p@();}',
     'wrong number of call arguments'),
    ('non-lvalue', 'int f(void){int x=0; return !(@&(x+1));}',
     'address-of requires an lvalue or function'),
    ('prefix-mismatch', 'int f(void){return sizeof u"a" @U"b";}',
     'incompatible prefixes on adjacent string literals'),
    ('restrict-nonpointer', 'void f(restrict int *p@){ (void)p; }',
     'restrict requires a pointer type'),
    ('incomplete-before-bound', 'int data[]; int f(void){return @sizeof data;} int data[3];',
     'size or alignment requires a complete object type'),
    ('parameter-hides-typedef', 'typedef int T; int f(T T, @T amount);',
     'expected int, unsigned int, or declared type name'),
    ('duplicate-formal', 'int f(int value, int @value);', 'duplicate parameter name'),
):
    column = marked.index('@') + 1
    source = marked.replace('@', '') + '\n'
    negative = write_case('reject-' + name, {'unit.c': source.encode()})
    (negative / 'unit.o').write_bytes(b'owned object')
    (negative / 'unit.d').write_bytes(b'owned dependencies')
    rejected = run([compiler, '-c', '-MMD', 'unit.c'], negative, 1)
    diagnostic = dict(file='unit.c', line=1, column=column, reason=reason)
    assert rejected.stderr == f'unit.c:1:{column}: error: {reason}\n'.encode(), (name, rejected.stderr)
    assert (negative / 'unit.o').read_bytes() == b'owned object'
    assert (negative / 'unit.d').read_bytes() == b'owned dependencies'
    run([*gcc, '-c', 'unit.c', '-o', 'bad.o'], negative, 1)
    manifest['rejects'].append(dict(name=name, files=[['unit.c', source]], diagnostic=diagnostic))

(results / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
print('PASS unchanged word.h, independent record scanner, 17 callback arities, and GCC links in both directions')
print(f'PASS {len(manifest["rejects"])} constraint diagnostics and retained outputs')
