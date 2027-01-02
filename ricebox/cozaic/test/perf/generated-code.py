#!/usr/bin/env python3
"""Time programs whose library was compiled by Cozaic or by a reference.

Each project's unmodified sources are compiled by every compiler. The
short driver in programs/ is always compiled by the reference, so only the
library differs. The runs of all compilers take turns, their output must be
equal, and the fastest of the rounds is reported: whole process, one run.

    python3 generated-code.py --cozaic PATH --musl-cc musl-gcc \\
        --include DIR [--zlib DIR] [--lua DIR] [--sqlite DIR]

--include is a musl usr/include. Each project is a source directory.
"""
import argparse
import pathlib
import shutil
import subprocess
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
# Library flags, files left out, and the arguments of the driver.
PROJECTS = {
    'zlib': (['-D_LARGEFILE64_SOURCE=1', '-DHAVE_HIDDEN'], (), ['8']),
    'lua': (['-DLUA_USE_POSIX'], ('lua.c', 'luac.c'), [HERE / 'programs/lua.lua']),
    'sqlite': (['-DSQLITE_THREADSAFE=0', '-DSQLITE_OMIT_LOAD_EXTENSION'], ('shell.c', 'wasm32-wasi-vfs.c'), []),
}
parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
parser.add_argument('--cozaic', type=pathlib.Path, action='append', required=True,
                    help='may be repeated to compare builds; use the large profile for SQLite')
parser.add_argument('--musl-cc', default='musl-gcc')
parser.add_argument('--include', type=pathlib.Path, required=True)
parser.add_argument('--rounds', type=int, default=7)
for name in PROJECTS:
    parser.add_argument('--' + name, type=pathlib.Path)
options = parser.parse_args()


def run(command, directory):
    start = time.perf_counter()
    result = subprocess.run(list(map(str, command)), cwd=directory, capture_output=True)
    elapsed = (time.perf_counter() - start) * 1000
    assert result.returncode == 0, (command, result.stderr.decode(errors='replace')[:2000])
    return elapsed, result.stdout


compilers = {str(path): [path.resolve(), '--target=x86_64-linux-musl', '--sysroot', 'sysroot']
             for path in options.cozaic}
for level in ('-O0', '-O1', '-O2'):
    compilers[f'{options.musl_cc} {level}'] = [options.musl_cc, '-w', level]

for name, (flags, skipped, arguments) in PROJECTS.items():
    source = getattr(options, name)
    if not source:
        continue
    with tempfile.TemporaryDirectory() as temporary:
        work = pathlib.Path(temporary)
        for file in source.glob('*.[ch]'):
            shutil.copy(file, work)
        shutil.copytree(options.include, work / 'sysroot/usr/include')
        units = sorted(file.name for file in work.glob('*.c') if file.name not in skipped)
        run([options.musl_cc, '-O1', '-w', '-I.', '-c', HERE / f'programs/{name}.c', '-o', 'driver.object'], work)
        programs, best = {}, {}
        for label, command in compilers.items():
            spent, objects = 0.0, []
            for unit in units:
                objects.append(f'{len(programs)}-{unit}.o')
                spent += run([*command, *flags, '-c', unit, '-o', objects[-1]], work)[0]
            program = work / f'program{len(programs)}'
            run([options.musl_cc, '-static', 'driver.object', *objects, '-lm', '-o', program], work)
            sizes = run(['size', *objects], work)[1].decode().splitlines()[1:]
            programs[label] = (program, spent, sum(int(row.split()[0]) for row in sizes))
        expected = None
        for _ in range(options.rounds):
            for label, (program, _, _) in programs.items():
                elapsed, output = run([program, *arguments], work)
                expected = expected or output
                assert output == expected, f'{label} changes the output of {name}'
                best[label] = min(elapsed, best.get(label, elapsed))
        print(f'{name}: {len(units)} units, output of all programs equal')
        for label, (_, spent, text) in programs.items():
            print(f'  {best[label]:8.0f} ms a run  {spent:8.0f} ms to compile  {text:9,} bytes of text  {label}')
