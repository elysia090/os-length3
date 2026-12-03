#!/usr/bin/env python3
"""Target LP64 integer contracts with pinned GCC and Worker replay."""
import argparse
import json
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for flag in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+flag, type=Path, required=True)
args = parser.parse_args()
co, old, root, out = map(Path.resolve, (args.compiler, args.baseline, args.reference_root, args.results))
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, LC_ALL='C')
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH',
            'COMPILER_PATH', 'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
gcc = root/'usr/bin/gcc'
triplet = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{triplet}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(command, cwd=out, status=0):
    settings = dict(env, PATH='') if command[0] in (co, old) else env
    result = subprocess.run(command, cwd=cwd, env=settings, capture_output=True, timeout=30)
    assert result.returncode == status, (command, result.returncode, result.stdout[-1000:], result.stderr)
    if status:
        assert not result.stdout
    return result


assert run([gcc, '-dumpmachine']).stdout == triplet.encode()+b'\n'
assert run([gcc, '-dumpfullversion']).stdout == b'16.2.0\n'


def files_at(name, files):
    cwd = out/name
    for path, data in files.items():
        dest = cwd/path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    return cwd


def sources(files):
    return [[name, data.decode('ascii')] for name, data in files.items()]


def record(name, cwd, files, *, object_file='unit.o', root_file='unit.c', deps=None, **options):
    artifact = name+'.o'
    (out/artifact).write_bytes((cwd/object_file).read_bytes())
    manifest['objects'].append(dict(name=name, root=root_file, object=artifact,
        dependencies=deps or list(files), files=sources(files), **options))


def snapshot(path):
    st = path.stat()
    return path.read_bytes(), st.st_ino, st.st_mtime_ns


def reject(name, cwd, files, message, file, line, col, options=(), **worker_options):
    for path, content in files.items():
        (cwd/path).write_bytes(content)
    keep = [snapshot(cwd/path) for path in ('unit.o', 'unit.d')]
    rejected = run([co, *options, '-c', '-MMD', 'unit.c'], cwd, 1)
    assert rejected.stderr == f'{file}:{line}:{col}: error: {message}\n'.encode(), (name, rejected.stderr)
    assert [snapshot(cwd/path) for path in ('unit.o', 'unit.d')] == keep
    manifest['rejects'].append(dict(name=name, files=sources(files),
        diagnostic=dict(file=file, line=line, column=col, reason=message), **worker_options))


mask64 = 2**64-1
literals = [
    ('2147483647', 2**31-1, 1), ('2147483648', 2**31, 1), ('4294967296', 2**32, 1),
    ('9223372036854775807', 2**63-1, 1), ('9223372036854775807LL', 2**63-1, 1),
    ('0x80000000', 2**31, 0), ('0x80000000L', 2**31, 1), ('0x100000000', 2**32, 1),
    ('0x7fffffffffffffff', 2**63-1, 1), ('0x8000000000000000L', 2**63, 0),
    ('0xffffffffffffffff', mask64, 0), ('0xffffffffffffffffLL', mask64, 0),
    ('0Xf123456789aBcDeFLLU', 0xf123456789abcdef, 0),
    ('037777777777', 2**32-1, 0), ('040000000000', 2**32, 1),
    ('0777777777777777777777', 2**63-1, 1), ('01000000000000000000000', 2**63, 0),
    ('01777777777777777777777uLL', mask64, 0), ('18446744073709551615U', mask64, 0),
    ('18446744073709551615uL', mask64, 0), ('18446744073709551615llU', mask64, 0),
    ('4294967295u', 2**32-1, 0), ('4294967296u', 2**32, 0),
    ('0x0000000000000000000000000000000076543210fEdCbA98', 0x76543210fedcba98, 1),
]
unit, driver = [], []
for i, (word, value, signed) in enumerate(literals):
    unit += [f'unsigned long long value{i}(void){{return {word};}}',
             f'int signed{i}(void){{return ({word}-{word}-1)<0;}}']
    driver += [f'unsigned long long value{i}(void); int signed{i}(void);']
driver += ['int main(void){']
for i, (_, value, signed) in enumerate(literals):
    driver += [f'if(value{i}()!=0x{value:x}ULL||signed{i}()!={signed})return {i+1};']
driver += ['return 0;}']
def encode(lines):
    return ('\n'.join(lines)+'\n').encode('ascii')

files = {'unit.c':encode(unit)}
work = files_at('literals', {**files, 'driver.c':encode(driver)})
run([co, '-c', '-MMD', 'unit.c'], work)
run([*ref, '-c', 'unit.c', '-o', 'gcc.o'], work)
run([*ref, '-static', '-no-pie', 'driver.c', 'unit.o', '-o', 'mixed'], work)
run([*ref, '-static', '-no-pie', 'driver.c', 'gcc.o', '-o', 'oracle'], work)
run(['./mixed'], work)
run(['./oracle'], work)
record('integer-literals', work, files)
assert (work/'unit.d').read_bytes() == b'unit.o: unit.c\n'

for name, word, reason in [
    ('decimal-signed-overflow', '9223372036854775808L', 'decimal integer literal exceeds signed long long'),
    ('decimal-overflow', '18446744073709551616UL', 'integer literal exceeds 64 bits'),
    ('octal-overflow', '02000000000000000000000ULL', 'integer literal exceeds 64 bits'),
    ('hex-overflow', '0x10000000000000000U', 'integer literal exceeds 64 bits'),
    ('invalid-octal', '0109', 'invalid digit in octal integer literal'),
    ('no-hex-digit', '0xU', 'expected hex digits'),
    ('mixed-long-suffix', '1uLl', 'invalid integer literal spelling or suffix'),
    ('repeated-unsigned-suffix', '1uLu', 'invalid integer literal spelling or suffix'),
    ('pp-number-boundary', '0xE+1', 'invalid integer literal spelling or suffix'),
]:
    data = f'#define BAD {word}\r\nunsigned long long test(void){{return BAD;}}\r\n'.encode()
    reject(name, work, {'unit.c':data}, reason, 'unit.c', 2, 38)

legacy = {'unit.c':b'#include "legacy.h"\nunsigned long long mix(int x){return x+VALUE;}\n',
          'legacy.h':b'#define VALUE 0xfedcba9876543210ULL\n'}
legacy_dir = files_at('unchanged', legacy)
run([old, '-c', '-MMD', 'unit.c'], legacy_dir)
kept = [(legacy_dir/path).read_bytes() for path in ('unit.o', 'unit.d')]
run([co, '-c', '-MMD', 'unit.c'], legacy_dir)
assert kept == [(legacy_dir/path).read_bytes() for path in ('unit.o', 'unit.d')]
record('unchanged-full-literal', legacy_dir, legacy)

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print(f'PASS {len(literals)} LP64 literal values and signedness against GCC 16.2, '
      f'{len(manifest["rejects"])} retained-output diagnostics, and unchanged ELF/dependencies')
