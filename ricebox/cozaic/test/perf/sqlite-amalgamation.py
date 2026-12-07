#!/usr/bin/env python3
"""Validate and time fresh compiles of the unchanged SQLite 3.54.1 amalgamation."""
from argparse import ArgumentParser
from hashlib import sha256, sha3_256
from itertools import permutations
import json
import os
from pathlib import Path
import random
import shutil
from statistics import median
import struct
import subprocess
from time import perf_counter_ns
from zipfile import ZipFile

ARCHIVE_SHA3 = '92281c86e2957f9b9305890f9ac04204caa7b677cc868dc326d942689df28e30'
SQLITE_FILES = {
    'sqlite3.c': '0c657666d819f261cc4007526ad57e1669de9949df7a8ea847aa284a2bf0ee52',
    'sqlite3.h': 'd6c84557261893439b341d2e6c35187ae3ea24fbfd843ad94616f72d89242b8c',
}

p = ArgumentParser(description=__doc__)
p.add_argument('--cozaic', type=Path, required=True, help='native compiler built with COZAIC_NATIVE_PROFILE=large')
p.add_argument('--archive', type=Path, required=True, help='official sqlite-amalgamation-3540100.zip')
p.add_argument('--reference-root', type=Path, required=True, help='pinned GCC 16.2.0 / musl 1.2.6 Ricebox root')
p.add_argument('--clang', type=Path, default=Path(shutil.which('clang') or 'clang'))
p.add_argument('--results', type=Path, required=True, help='new directory on tmpfs')
p.add_argument('--cycles', type=int, default=1, help='each cycle uses all six orders; 0 verifies without timing')
p.add_argument('--portable-references', action='store_true', help='separate run with the GCC/Clang vendor macros disabled')
args = p.parse_args()
affinity = sorted(os.sched_getaffinity(0))
if args.cycles < 0 or (args.cycles and len(affinity) != 1):
    p.error('cycles must be nonnegative; for timing pin one logical CPU with taskset')
cozaic, archive, root, clang = (x.resolve(strict=True) for x in
                                (args.cozaic, args.archive, args.reference_root, args.clang))
gcc, ld, lib = root / 'usr/bin/gcc', root / 'usr/bin/ld', root / 'usr/lib'
gcc_lib = lib / 'gcc/x86_64-alpine-linux-musl/16.2.0'
head = [lib / 'crt1.o', lib / 'crti.o', gcc_lib / 'crtbeginT.o']
tail = ['--start-group', lib / 'libc.a', gcc_lib / 'libgcc.a', '--end-group',
        gcc_lib / 'crtend.o', lib / 'crtn.o']
work = args.results.resolve()
work.mkdir(parents=True)
shutil.copytree(root / 'usr/include', work / 'sysroot/usr/include', symlinks=True)
assert sha3_256(archive.read_bytes()).hexdigest() == ARCHIVE_SHA3, 'unexpected SQLite release archive'
with ZipFile(archive) as release:
    for name, digest in SQLITE_FILES.items():
        payload = release.read(f'sqlite-amalgamation-3540100/{name}')
        assert sha256(payload).hexdigest() == digest, name
        (work / name).write_bytes(payload)

oracle = work / 'sqlite-oracle.c'
shutil.copyfile(Path(__file__).with_name(oracle.name), oracle)
env = {**os.environ, 'LC_ALL': 'C', 'TZ': 'UTC', 'SOURCE_DATE_EPOCH': '0'}
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'OBJC_INCLUDE_PATH',
            'GCC_EXEC_PREFIX', 'COMPILER_PATH', 'LIBRARY_PATH'):
    env.pop(key, None)
common = ['-std=c17', '-O0', '-I.']
if args.portable_references:
    common += ['-U__GNUC__', '-U__clang__', '-U__has_attribute']
commands = {
    'cozaic': [cozaic, '--target=x86_64-linux-musl', '-I.', '--sysroot', 'sysroot'],
    'gcc': [gcc, '--sysroot=sysroot', *common],
    'clang': [clang, '--target=x86_64-linux-musl', '-nostdinc', '-isystem', 'sysroot/usr/include', *common],
}


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def run(*argv):
    result = subprocess.run(list(map(str, argv)), cwd=work, env=env, capture_output=True, timeout=90)
    if result.returncode:
        raise RuntimeError((result.args, result.returncode, result.stderr.decode(errors='replace')))
    return result


def elf(path, kind):
    with path.open('rb') as f:
        header = f.read(64)
    assert header[:7] == b'\x7fELF\x02\x01\x01'
    assert struct.unpack_from('<HH', header, 16) == (kind, 62), path


def compile_unit(lane, trial):
    obj = work / lane / 'sqlite3.o'
    dep = obj.with_suffix('.d')
    obj.unlink(missing_ok=True)
    dep.unlink(missing_ok=True)
    before = perf_counter_ns()
    result = run(*commands[lane], '-c', 'sqlite3.c', '-MD', '-o', obj)
    elapsed = (perf_counter_ns() - before) / 1e6
    (obj.parent / f'{trial}.stderr').write_bytes(result.stderr)
    assert not result.stdout and obj.is_file() and dep.is_file(), lane
    elf(obj, 1)
    return elapsed, {'object_sha256': digest(obj), 'object_bytes': obj.stat().st_size, 'depfile_sha256': digest(dep)}


def verify(lane):
    d = work / lane
    executable = d / 'oracle'
    run(ld, '-m', 'elf_x86_64', '-static', '--build-id=none', '-o', executable,
        *head, 'sqlite-oracle.o', d / 'sqlite3.o', *tail)
    elf(executable, 2)
    result = run(executable, d / 'fresh.db')
    assert not result.stderr
    (d / 'oracle.stdout').write_bytes(result.stdout)
    return {'stdout_sha256': digest(d / 'oracle.stdout'), 'database_sha256': digest(d / 'fresh.db')}


run(gcc, '--sysroot=sysroot', '-std=c17', '-O0', '-I.', '-c', oracle.name, '-o', 'sqlite-oracle.o')
baseline, correctness, records = {}, {}, []
for lane in commands:
    (work / lane).mkdir()
    elapsed, baseline[lane] = compile_unit(lane, 'warmup')
    correctness[lane] = verify(lane)
    print(f'linked oracle: {lane}, warm-up {elapsed:.3f} ms', flush=True)
assert correctness['cozaic'] == correctness['gcc'] == correctness['clang'], correctness

orders = list(permutations(commands))
rng = random.Random(0x534C3137)
for _ in range(args.cycles):
    rng.shuffle(orders)
    for order in orders:
        times = {}
        for lane in order:
            times[lane], observed = compile_unit(lane, f'trial-{len(records)}')
            assert observed == baseline[lane], (lane, observed)
        records.append({'order': order, 'milliseconds': times})
        print(order, times, flush=True)

summary = {}
if records:
    summary['p50_ms'] = {lane: median(r['milliseconds'][lane] for r in records) for lane in commands}
    summary['paired_median_reference_over_cozaic'] = {
        lane: median(r['milliseconds'][lane] / r['milliseconds']['cozaic'] for r in records)
        for lane in ('gcc', 'clang')
    }
evidence = {
    'affinity': affinity, 'host': list(os.uname()),
    'commands': {lane: list(map(str, cmd)) for lane, cmd in commands.items()},
    'tools': {tool.name: run(tool, '--version').stdout.decode().splitlines()[0] for tool in (gcc, clang, ld)},
    'cozaic_sha256': digest(cozaic), 'libc_sha256': digest(lib / 'libc.a'), 'oracle_source_sha256': digest(oracle),
    'archive_sha3_256': ARCHIVE_SHA3, 'source_sha256': SQLITE_FILES, 'portable_references': args.portable_references,
    'outputs': baseline, 'correctness': correctness, 'summary': summary, 'records': records,
    'clock': 'fresh process, with depfile; input files warm; external link and SQL outside timer',
}
(work / 'timing.json').write_text(json.dumps(evidence, indent=2) + '\n')
print(summary)
