#!/usr/bin/env python3
"""Differential for one explicit -MT object target in real Cozaic/GCC/Make."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True,
               help='unpacked Ricebox root containing GCC 16.2.0 and GNU Make')
args = p.parse_args()
compiler = str(args.compiler.resolve())
root = args.reference_root.resolve()
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for key in ('MAKEFLAGS', 'MAKEFILES', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS',
            'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)


def run(argv, cwd=None, *, status=0, path=None):
    proc = subprocess.run(argv, cwd=cwd, env=env if path is None else {**env, 'PATH': path},
                          capture_output=True, timeout=10)
    assert proc.returncode == status, (argv, proc.returncode, proc.stdout, proc.stderr)
    return proc


cc = str(root/'usr/bin/gcc')
version = run([cc, '-dumpfullversion']).stdout.decode().strip()
assert version == '16.2.0', ('wrong reference compiler', version)
target = run([cc, '-dumpmachine']).stdout.decode().strip()
gcc = [cc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
make = str(root/'usr/bin/make')
oracle = os.environ.get('CC_ORACLE', 'cc')
suffix = b': unit.c local/value.h\n'
epoch = 1700000000


def fixture(d):
    (d/'local').mkdir(parents=True)
    (d/'build').mkdir()
    (d/'unit.c').write_text('#include "local/value.h"\nint value(void) { return VALUE; }\n')
    (d/'local/value.h').write_text('#define VALUE 7\n')
    for name in ('unit.c', 'local/value.h'):
        os.utime(d/name, (epoch, epoch))


def observe(d, obj, expected):
    # Only the independent oracle is linked by the host compiler. The output
    # supplied here is the real target object from the compiler under test.
    (d/'oracle.c').write_text(f'int value(void); int main(void) {{return value() != {expected};}}\n')
    run([oracle, 'oracle.c', obj, '-o', 'oracle'], d)
    run(['./oracle'], d)


def make_case(d, cc_args, explicit):
    fixture(d)
    # Model a producer that writes a temporary object and then publishes it
    # under the rule name. Only -MT communicates the *final* name to the .d.
    mt = ' -MT $@' if explicit else ''
    (d/'Makefile').write_text(
        'build/live.o: unit.c\n'
        f'\t$(COMPILE) -c unit.c -o stage.o -MMD -MF live.d{mt}\n'
        '\tmv stage.o $@\n'
        '-include live.d\n')
    cmd = [make, '-rR', '--no-print-directory', 'build/live.o',
           'COMPILE=' + shlex.join(cc_args)]
    run(cmd, d)
    dest = d/'build/live.o'
    expect_rule = b'build/live.o' if explicit else b'stage.o'
    assert (d/'live.d').read_bytes() == expect_rule + suffix
    assert not (d/'stage.o').exists()
    os.utime(dest, (epoch + 1, epoch + 1))
    first = dest.read_bytes()
    run([*cmd, '-q'], d)
    run(cmd, d)
    assert dest.stat().st_mtime_ns == (epoch + 1)*10**9 and dest.read_bytes() == first
    observe(d, 'build/live.o', 7)
    (d/'local/value.h').write_text('#define VALUE 8\n')
    os.utime(d/'local/value.h', (epoch + 2, epoch + 2))
    run([*cmd, '-q'], d, status=1 if explicit else 0)
    run(cmd, d)
    assert (d/'live.d').read_bytes() == expect_rule + suffix
    assert (dest.read_bytes() != first) == explicit
    observe(d, 'build/live.o', 8 if explicit else 7)
    run([*cmd, '-q'], d)


with tempfile.TemporaryDirectory(prefix='cozaic-dep-target-') as work:
    work = Path(work)
    for name, cc_args in (('gcc', gcc), ('cozaic', [compiler])):
        d = work/name
        fixture(d)
        cmd = [*cc_args, '-c', 'unit.c', '-o', 'stage.o', '-MMD']
        # Deliberately omit -MF: the sidecar is stage.d, not build/a.d.
        # Test the released CLI with no tool discoverable on PATH.
        opt = {'path': ''} if name == 'cozaic' else {}
        before = None
        for flags, rule in (([], b'stage.o'), (['-MT', 'build/a.o'], b'build/a.o'),
                            (['-MTbuild/b.o'], b'build/b.o')):
            run(cmd + flags, d, **opt)
            assert (d/'stage.d').read_bytes() == rule + suffix
            obj = (d/'stage.o').read_bytes()
            assert obj.startswith(b'\x7fELF') and (before is None or obj == before)
            before = obj
            assert not list((d/'build').iterdir())  # rule target never opened
        make_case(work/f'{name}-correct', cc_args, True)
        make_case(work/f'{name}-control', cc_args, False)
        if name == 'gcc':
            # -MT is verbatim, -MQ quotes for Make. Never parse these strings
            # as recipes. The Cozaic subset admits neither raw multi-target
            # syntax nor a user-provided target needing quoting.
            run(cmd + ['-MT', 'two words.o'], d)
            assert (d/'stage.d').read_bytes() == b'two words.o' + suffix
            run(cmd + ['-MQ', 'two words.o'], d)
            assert (d/'stage.d').read_bytes() == b'two\\ words.o' + suffix
        else:
            long = 'a' * (4095 - 2) + '.o'
            run(cmd + ['-MT', long], d, **opt)
            assert (d/'stage.d').read_bytes() == long.encode() + suffix
            good = [(d/x).read_bytes() for x in ('stage.o', 'stage.d')]
            invalid = [
                [], [''], ['.PHONY'], ['.c.o'], ['a.o b.o'], ['a#b.o'], ['a:b.o'],
                ['a=b.o'], ['a%b.o'], ['a$b.o'], ['a|b.o'], ['a;b.o'], ['a\nb.o'],
                ['bad\\name.o'], ['x' + long], ['a.o', '-MTb.o'],
            ]
            for tail in invalid:
                run(cmd + ['-MT', *tail], d, status=2, **opt)
            run(cmd + ['-MQ', 'a.o'], d, status=2, **opt)
            run([compiler, '-c', 'unit.c', '-o', 'stage.o', '-MTa.o'], d, status=2, **opt)
            run([compiler, '-E', '-P', 'unit.c', '-MTa.o'], d, status=2, **opt)
            assert [(d/x).read_bytes() for x in ('stage.o', 'stage.d')] == good
            assert not list(d.rglob('.cozaic-*.tmp'))

    # A separately instrumented build of the same CLI (the preceding
    # acceptance used the uninstrumented binary). The scope is application
    # calls; this is not a kernel syscall or machine-instruction counter.
    d = work/'trace'
    fixture(d)
    here = Path(__file__).resolve().parent
    src = here.parents[1]/'src'
    traced = str(d/'trace-cozaic')
    run([oracle, '-std=c11', '-O2', '-Wall', '-Wextra', '-Werror',
         *(str(src/f) for f in ('driver/native/cli.c', 'preprocess/preprocess.c', 'preprocess/condition.c',
                            'preprocess/macros.c', 'compiler/c-to-elf.c')),
         str(here/'dep-target-trace.c'), '-Wl,--wrap=write,--wrap=pp_feed,--wrap=compiler_run',
         '-o', traced], d)
    for flags, rule in (([], b'stage.o'), (['-MTbuild/a.o'], b'build/a.o')):
        log = run([traced, '-c', 'unit.c', '-o', 'stage.o', '-MMD', *flags],
                  d, path='').stderr.decode().splitlines()
        feeds = [f'feed {(d/f).stat().st_size}' for f in ('unit.c', 'local/value.h')]
        size = (d/'stage.o').stat().st_size
        assert log[:3] == [*feeds, f'object {size}'], log
        assert all(s.startswith('write ') for s in log[3:]), log
        # write_all also handles short writes: the byte bound is on the
        # delivered lengths, not on one syscall per artifact.
        assert sum(int(s.split()[1]) for s in log[3:]) == size + len(rule + suffix), log
        assert (d/'stage.d').read_bytes() == rule + suffix
        print(f'{rule.decode()}: ' + ', '.join(log))

print('PASS: real CLI; GCC 16.2.0 and ' + run([make, '--version']).stdout.decode().splitlines()[0] +
      '; separate/attached -MT, identical same-compiler ELF, literal .d, '
      'Make no-op and header rebuild 7 -> 8 (no -MT control stays 7), fail-closed subset')
