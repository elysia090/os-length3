#!/usr/bin/env python3
"""Run the checks of this directory side by side.

Give one directory for each native profile, as build.sh fills them. A check
says by its own required options what it needs. One that needs something not
offered here, such as a reference root, is named with what it lacks and is
not counted as passed.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
DIRECTORIES = ('cli', 'preprocess', 'language', 'abi')
LIMIT = 300  # Seconds of one check.

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--compact', type=Path, required=True, help='build.sh output of the default profile')
parser.add_argument('--wide', type=Path, help='build.sh output with COZAIC_NATIVE_PROFILE=wide')
parser.add_argument('--large', type=Path, help='build.sh output with COZAIC_NATIVE_PROFILE=large')
parser.add_argument('--reference-root', type=Path, help='unpacked Ricebox root with its GCC')
parser.add_argument('--loader', type=Path, default=Path('/lib/ld-musl-x86_64.so.1'), help='musl program loader')
parser.add_argument('--cc', default=shutil.which(os.environ.get('CC', 'cc')), help='reference compiler')
parser.add_argument('checks', nargs='*', help='file names without .py; all when none is given')
offered = parser.parse_args()

compiler = offered.compact.resolve() / 'cozaic'
offers = {'compiler': compiler, 'cozaic': compiler, 'compact': compiler, 'reference-cc': offered.cc, 'cc': offered.cc}
for name in ('wide', 'large'):
    if getattr(offered, name): offers[name] = getattr(offered, name).resolve() / 'cozaic'
if offered.wide: offers['seed'] = offers['wide']
if offered.reference_root: offers['reference-root'] = offered.reference_root.resolve()
if offered.loader.exists(): offers['loader'] = offered.loader.resolve()
environment = {**os.environ, 'PYTHONDONTWRITEBYTECODE': '1', 'COZAIC': str(compiler),
               'COZAIC_WASM': str(compiler.with_suffix('.wasm'))}


def required(check: Path) -> list[str] | None:
    """The options a check cannot run without, or None for a module of others."""
    said = subprocess.run([sys.executable, check, '--help'], capture_output=True, text=True, env=environment, timeout=60)
    if said.returncode or not said.stdout.startswith('usage:'): return None
    usage = re.sub(r'\[[^\]]*\]', '', said.stdout.split('\n\n')[0])
    usage = re.sub(r'\(([^|]*)\|[^)]*\)', r'\1', usage)  # Of a choice, the first.
    return re.findall(r'--([a-z-]+)', usage)


def run(check: Path, work: Path) -> tuple[str, str, float]:
    options = required(check)
    if options is None: return 'module', '', 0
    results, command = work / check.parent.name / check.stem, [sys.executable, str(check)]
    for option in options:
        if option in ('results', 'report'): command += ['--' + option, str(results)]
        elif option in offers: command += ['--' + option, str(offers[option])]
        else: return 'lacks', '--' + option, 0
    results.parent.mkdir(exist_ok=True)
    began = time.monotonic()
    try: done = subprocess.run(command, capture_output=True, text=True, errors='replace', env=environment, cwd=work, timeout=LIMIT)
    except subprocess.TimeoutExpired: return 'failed', f'no end after {LIMIT} s', LIMIT
    return 'failed' if done.returncode else 'passed', (done.stdout + done.stderr).strip(), time.monotonic() - began


checks = [check for directory in DIRECTORIES for check in sorted((HERE / directory).glob('*.py'))
          if not offered.checks or check.stem in offered.checks]
if missing := set(offered.checks) - {check.stem for check in checks}: parser.error('no such check: ' + ', '.join(sorted(missing)))
count = {'passed': 0, 'failed': 0, 'lacks': 0, 'module': 0}
with tempfile.TemporaryDirectory(prefix='cozaic-checks-') as work, concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
    for check, (state, said, seconds) in zip(checks, pool.map(lambda check: run(check, Path(work)), checks)):
        count[state] += 1
        name = f'{check.parent.name}/{check.stem}'
        if state == 'passed': print(f'passed  {name}  {seconds:.1f} s')
        elif state == 'lacks': print(f'not run {name}: needs {said}')
        elif state == 'failed': print(f'FAILED  {name}\n' + '\n'.join('        ' + line for line in said.split('\n')[-30:]))
        sys.stdout.flush()
print(f"{count['passed']} passed, {count['failed']} failed, {count['lacks']} not run")
sys.exit(1 if count['failed'] or not count['passed'] else 0)
