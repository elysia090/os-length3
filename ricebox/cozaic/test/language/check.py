#!/usr/bin/env python3
"""Check which programs the compiler takes, what it says about the others,
and that the ones it takes behave as they do under a reference compiler.

    python3 check.py --compiler COZAIC [--cc cc]

programs/      run under both compilers, and must print the same
accepted.txt   units that must compile, separated by lines of four slashes
rejected.txt   the same, each after the diagnostic it must get
"""
import argparse
import concurrent.futures
import os
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
parser.add_argument('--compiler', type=pathlib.Path, required=True)
parser.add_argument('--cc', default='cc')
options = parser.parse_args()
cozaic = [options.compiler.resolve(), '--target=x86_64-linux-musl']


def run(command, directory):
    return subprocess.run(list(map(str, command)), cwd=directory, capture_output=True, text=True, timeout=30)


def units(name):
    """Yield (expected diagnostic, source) of every unit in a file."""
    for unit in (HERE / name).read_text().split('////')[1:]:
        head, source = unit.split('\n', 1)
        yield head.strip(), source


def check_unit(work, number, expected, source):
    name = f'unit{number}.c'
    (work / name).write_text(source)
    result = run([*cozaic, '-c', name, '-o', f'unit{number}.o'], work)
    said = result.stderr.strip()
    wanted = f'{name}:{expected}' if expected else ''
    if said == wanted and result.returncode == bool(expected):
        return None
    return f'{source.strip()}\n  expected {wanted or "an object"}\n  got      {said or "an object"}'


def check_program(work, path):
    outputs = []
    base = work / path.stem
    for kind, compile_ in (('ours', cozaic),
                           ('reference', [options.cc, '-w', '-O1', '-fwrapv', '-fno-strict-aliasing'])):
        for command in ([*compile_, '-c', path, '-o', f'{base}.{kind}.o'],
                        [options.cc, f'{base}.{kind}.o', '-o', f'{base}.{kind}']):
            built = run(command, work)
            if built.returncode:
                return f'{path.name}: {built.stderr}'
        result = run([f'{base}.{kind}'], work)
        outputs.append((result.returncode, result.stdout))
    return None if outputs[0] == outputs[1] else f'{path.name}: {outputs[0]} instead of {outputs[1]}'


with tempfile.TemporaryDirectory() as temporary, \
        concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
    work = pathlib.Path(temporary)
    cases = [*units('accepted.txt'), *units('rejected.txt')]
    programs = sorted((HERE / 'programs').glob('*.c'))
    jobs = [pool.submit(check_unit, work, i, *case) for i, case in enumerate(cases)]
    jobs += [pool.submit(check_program, work, path) for path in programs]
    failures = [job.result() for job in jobs if job.result()]
for failure in failures:
    print(failure)
print(f'{len(failures)} of {len(cases)} units and {len(programs)} programs failed')
raise SystemExit(bool(failures))
