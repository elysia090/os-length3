#!/usr/bin/env python3
"""Build Cozaic's native compiler twice with Cozaic and pinned musl linking."""
from argparse import ArgumentParser
from hashlib import sha256
import json
from pathlib import Path
import shutil
import struct
import subprocess

p = ArgumentParser(description=__doc__)
p.add_argument('--seed', type=Path, required=True, help='native cozaic from this tree, built with COZAIC_NATIVE_PROFILE=wide')
p.add_argument('--reference-root', type=Path, required=True, help='the pinned GCC 16.2.0/musl 1.2.6 Ricebox root')
p.add_argument('--results', type=Path, required=True, help='new directory for all objects, depfiles and binaries')
a = p.parse_args()
seed, root, work = map(Path.resolve, (a.seed, a.reference_root, a.results))
project = Path(__file__).resolve().parents[2]
# Toolchain and runtime objects are the only bootstrap inputs besides the
# seed and original sources. No assembler or C driver runs in either stage.
ld = root/'usr/bin/ld'
lib = root/'usr/lib'
gcc_lib = lib/'gcc/x86_64-alpine-linux-musl/16.2.0'
head = [lib/'crt1.o', lib/'crti.o', gcc_lib/'crtbeginT.o']
tail = ['--start-group', lib/'libc.a', gcc_lib/'libgcc.a', '--end-group', gcc_lib/'crtend.o', lib/'crtn.o']
for path in (seed, ld, *head, *(x for x in tail if isinstance(x, Path))):
    assert path.is_file(), path
work.mkdir(parents=True)
shutil.copytree(project/'src', work/'src')
shutil.copytree(project/'runtime', work/'runtime')
shutil.copytree(root/'usr/include', work/'sysroot/usr/include', symlinks=True)

env = {'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '0', 'PATH': ''}
sources = ['src/driver/native/cli.c'] + sorted(
    str(path.relative_to(project)) for folder in ('src/preprocess', 'src/compiler')
    for path in (project/folder).rglob('*.c'))
target = '--target=x86_64-linux-musl'


def run(*command, status=0):
    r = subprocess.run(list(map(str, command)), cwd=work, env=env,
                       capture_output=True, timeout=60)
    assert r.returncode == status, (r.args, r.returncode, r.stderr.decode(errors='replace'))
    return r


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def elf_kind(path, kind):
    h = path.read_bytes()[:64]
    assert h[:7] == b'\x7fELF\x02\x01\x01' and struct.unpack_from('<HH', h, 16) == (kind, 62), path


def compile_unit(compiler, source, out, status=0, *, flags=()):
    return run(compiler, target, *flags, '-I', '.', '--sysroot', 'sysroot', '-c', source,
               '-o', out, '-MD', '-MF', out.with_suffix('.d'), '-MT', out.name, status=status)


def link(out, objects):
    run(ld, '-m', 'elf_x86_64', '-static', '--build-id=none', '-o', out, *head, *objects, *tail)
    elf_kind(out, 2)


def build(compiler, stage):
    d = work/stage
    d.mkdir()
    objects = []
    for source in sources:
        out = d/Path(source).with_suffix('.o').name
        compile_unit(compiler, source, out, flags=('-DCOZAIC_WIDE_HOST=1',))
        elf_kind(out, 1)
        objects.append(out)
    exe = d/'cozaic'
    link(exe, objects)
    return exe, objects


first, stage1 = build(seed, 'stage1')
second, stage2 = build(first, 'stage2')
assert first.read_bytes() == second.read_bytes(), 'non-identical stage binaries'
for a, b in zip(stage1, stage2):
    assert a.read_bytes() == b.read_bytes(), (a, b)
    assert a.with_suffix('.d').read_bytes() == b.with_suffix('.d').read_bytes(), (a, b, 'dependencies')

# Put declarations, relocations and a diagnostic beyond both old compact
# ceilings. Use a real link and execution, not just the parser reporting success.
checks = work/'checks'
checks.mkdir()
prefix = b'static void pad(void){' + b';' * 65550 + b'}\n'
prefix = prefix.ljust((1 << 18) + 13, b' ')
probes = b'''
enum { tag = 7 };
struct Late { int x; };
static struct Late state;
static unsigned long long word = WITNESS;
static unsigned long long read_word(int n, const int values[n]) {
    return values[0] ? word : 0;
}
static int legacy(value)
enum Legacy { legacy_adjustment = 0 } value;
{
    return value + legacy_adjustment;
}
unsigned long long witness(int add, int *count, const char **text) {
    int values[] = { tag, 0 };
    pad();
    state.x += legacy(add);
    *count = state.x;
    *text = "late literal";
    return read_word(2, values);
}
'''
driver = b'''#include "value.h"
unsigned long long witness(int, int *, const char **);
int main(void) {
    const char *s;
    int n;
    if (witness(0, &n, &s) != WITNESS || n || s[0] != 'l' || s[11] != 'l') return 1;
    return witness(3, &n, &s) != WITNESS || n != 3;
}
'''
(checks/'probe.c').write_bytes(b'#include "value.h"\n' + prefix + probes)
(checks/'main.c').write_bytes(driver)
(checks/'value.h').write_text('#define WITNESS 0xeaeabedded00beefULL\n')
(checks/'at-limit.c').write_bytes(b'int limit(void){return 9;}\n'.ljust(384 * 1024, b' '))
(checks/'past-limit.c').write_bytes((checks/'at-limit.c').read_bytes() + b' ')

reference = None
for i, compiler in enumerate((seed, first, second)):
    lane = checks/f'run{i}'
    lane.mkdir()
    probe, main, limit = [lane/(name+'.o') for name in ('probe', 'main', 'limit')]
    compile_unit(compiler, 'checks/probe.c', probe)
    compile_unit(compiler, 'checks/main.c', main)
    compile_unit(compiler, 'checks/at-limit.c', limit)
    atomics = lane/'cozaic-atomics.o'
    compile_unit(compiler, 'runtime/atomic-objects.c', atomics)
    elf_kind(atomics, 1)
    app = lane/'app'
    link(app, [probe, main])
    run(app)
    bytes_here = [x.read_bytes() for x in (probe, main, limit, app, atomics, probe.with_suffix('.d'))]
    if reference is None:
        reference = bytes_here
    assert bytes_here == reference, compiler
    assert bytes_here[-1] == b'probe.o: checks/probe.c checks/value.h\n'
    limit_dep = limit.with_suffix('.d').read_bytes()
    bad = compile_unit(compiler, 'checks/past-limit.c', limit, status=1)
    assert bad.stderr == b'checks/past-limit.c:2:1: error: expanded source exceeds 384 KiB\n', bad.stderr
    assert limit.read_bytes() == bytes_here[2] and limit.with_suffix('.d').read_bytes() == limit_dep
    src = checks/'probe.c'
    original = src.read_bytes()
    src.write_bytes(original + b'int bad(void){return missing;}\n')
    try:
        rejected = compile_unit(compiler, 'checks/probe.c', probe, status=1)
    finally:
        src.write_bytes(original)
    line = len(original.splitlines()) + 1
    assert rejected.stderr == f'checks/probe.c:{line}:22: error: unknown variable\n'.encode(), rejected.stderr
    assert probe.read_bytes() == bytes_here[0] and probe.with_suffix('.d').read_bytes() == bytes_here[-1]

report = dict(native_profile='wide', seed=digest(seed), linker=digest(ld), stage1=digest(first), stage2=digest(second),
              objects={x.name: digest(x) for x in stage2},
              atomics=digest(checks/'run2/cozaic-atomics.o'),
              files={str(x.relative_to(root)): digest(x) for x in [*head, *(x for x in tail if isinstance(x, Path))]})
(work/'manifest.json').write_text(json.dumps(report, indent=2) + '\n')
print('PASS: every native translation unit, depfile, executable, and linked witness agrees across bootstrap stages')
