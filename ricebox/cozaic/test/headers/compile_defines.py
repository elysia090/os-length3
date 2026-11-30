#!/usr/bin/env python3
"""Real Make -c CPPFLAGS contract for the narrow integer command-line macros."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, help='unpacked Ricebox Linux root; reference is host gcc if omitted')
p.add_argument('--results', type=Path, help='optional directory for mixed-link object witnesses')
a = p.parse_args()
cozaic = str(a.compiler.resolve())
# The reference driver/as/cc1 can be run directly from the pinned root;
# native libc is only used by the separate oracle and is not a Cozaic dependency.
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for name in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES'):
    env.pop(name, None)
reference = ['gcc']
if a.reference_root:
    root = a.reference_root.resolve()
    reference = [str(root/'usr/bin/gcc')]
    target = subprocess.check_output([*reference, '-dumpmachine'], env=env, text=True).strip()
    version = subprocess.check_output([*reference, '-dumpfullversion'], env=env, text=True).strip()
    libexec = root/'usr/libexec/gcc'/target/version
    assert (libexec/'cc1').is_file() and (root/'usr/bin/as').is_file()
    reference.extend([f'-B{libexec}/', f'-B{root}/usr/bin/'])


def run(cwd, argv, *, process_env=env, check=True):
    r = subprocess.run(argv, cwd=cwd, env=process_env, capture_output=True, timeout=10)
    if check and r.returncode:
        raise AssertionError((argv, r.returncode, r.stdout, r.stderr))
    return r


makefile = '''include config.mk
.PHONY: all
all: app
app: configured.o ordinary.o main.o
	$(LINKER) -o $@ $^
configured.o: configured.c config.mk
	$(COMPILE) $(CPPFLAGS) -c $< -o $@ -MMD -MF configured.d
ordinary.o: ordinary.c
	$(COMPILE) -c $< -o $@ -MMD
main.o: main.c
	$(LINKER) -c $< -o $@
-include configured.d ordinary.d
'''
source = '''#include "local/value.h"
int configured(void) { return CLI_NUMBER; }
int enabled(void) { return CLI_ENABLE + LOCAL_VALUE; }
unsigned quotient(void) { return CLI_UNSIGNED / 2; }
'''
oracle = '''#include <stdio.h>
int configured(void), enabled(void), ordinary(void);
unsigned quotient(void);
int main(void) {
    printf("%d %d %u %d\\n", configured(), enabled(), quotient(), ordinary());
    return 0;
}
'''
# The reconfiguration changes only one digit. Make's explicit config.mk
# prerequisite makes that edit visible; changing an environment variable alone
# does not make GNU Make rebuild an otherwise up-to-date object.
flags = '-DCLI_NUMBER=7 -D CLI_ENABLE -DCLI_UNSIGNED=0xffffffffU'
flags2 = flags.replace('NUMBER=7', 'NUMBER=8')
cc = os.environ.get('CC_ORACLE', 'gcc')
with tempfile.TemporaryDirectory(prefix='cozaic-compile-defines-') as work:
    work = Path(work)
    answers = {}
    for arm, compile_argv in (('gcc', reference), ('cozaic', [cozaic])):
        case = work/arm
        (case/'local').mkdir(parents=True)
        for name, text in {
            'Makefile':makefile, 'configured.c':source,
            'main.c':oracle, 'ordinary.c':'int ordinary(void) { return 3; }\n',
            'local/value.h':'#define LOCAL_VALUE 20\n',
            'config.mk':'CPPFLAGS := '+flags+'\n',
        }.items():
            (case/name).write_text(text)
        make = ['make', '-rR', '--no-print-directory', 'all', f'COMPILE={shlex.join(compile_argv)}', f'LINKER={cc}']
        run(case, make)
        targets = ['configured.o', 'ordinary.o', 'main.o', 'app']
        mtimes = {f: (case/f).stat().st_mtime_ns for f in targets}
        answers[arm] = [run(case, ['./app']).stdout]
        assert (case/'configured.d').read_bytes() == b'configured.o: configured.c local/value.h\n'
        assert (case/'ordinary.d').read_bytes() == b'ordinary.o: ordinary.c\n'
        good = ['configured.o', 'configured.d']
        before = tuple((case/f).read_bytes() for f in good)
        elf = run(case, ['readelf', '-hW', 'configured.o']).stdout
        assert b'ELF64' in elf and b'REL (Relocatable file)' in elf and b'X86-64' in elf
        run(case, [*make, '-q'])
        run(case, make)
        assert {f: (case/f).stat().st_mtime_ns for f in targets} == mtimes
        (case/'config.mk').write_text('CPPFLAGS := '+flags2+'\n')
        # Typical build filesystems store nanoseconds. Guard against equal
        # mtimes without sleeps or moving the prerequisite into the future.
        if (case/'config.mk').stat().st_mtime_ns <= mtimes['configured.o']:
            raise AssertionError('test filesystem did not order config.mk edit after its object')
        run(case, make)
        assert {f for f in targets if (case/f).stat().st_mtime_ns != mtimes[f]} == {'configured.o', 'app'}
        after = tuple((case/f).read_bytes() for f in good)
        assert before[0] != after[0] and before[1] == after[1]
        answers[arm].append(run(case, ['./app']).stdout)
        if a.results:
            out = a.results.resolve()
            out.mkdir(parents=True, exist_ok=True)
            for change, contents in (('before', before), ('after', after)):
                for suffix, data in zip(('o','d'), contents):
                    (out/f'{arm}-{change}.{suffix}').write_bytes(data)
    assert answers['gcc'] == answers['cozaic'] == [b'7 21 2147483647 3\n', b'8 21 2147483647 3\n']

    case = work/'cozaic'
    # Use the actual CLI executable with no compiler on PATH. These are
    # outside the admitted subset, not claims that GCC also rejects them.
    direct = [cozaic, '-c', 'configured.c', '-o', 'configured.o', '-MMD']
    no_tools = {**env, 'PATH': ''}
    run(case, [*direct, *shlex.split(flags2)], process_env=no_tools)
    good = tuple((case/f).read_bytes() for f in ('configured.o','configured.d'))
    for more, reason in (
        (['-DCLI_NUMBER=1+2'], b'invalid command-line integer macro'),
        (['-DCLI_NUMBER='], b'macro value must be a single integer token'),
        (['-DCLI_NUMBER=9'], b'conflicting macro definition'),
        (['-DMACRO(x)=1'], b'invalid command-line integer macro'),
    ):
        r = run(case, [*direct, *shlex.split(flags2), *more], process_env=no_tools, check=False)
        assert r.returncode and not r.stdout and reason in r.stderr, r
        assert tuple((case/f).read_bytes() for f in ('configured.o','configured.d')) == good
        assert not list(case.glob('.cozaic-*.tmp'))
print('PASS: bounded -D on -c via Make CPPFLAGS; pinned behavior, dependencies, no-op, one-digit edit, and fail-closed publication')
