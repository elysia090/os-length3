#!/usr/bin/env python3
"""Build real consumers, count report filters and exercise checker failures."""
import argparse
from collections import Counter
import hashlib
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--baseline', type=Path, help='path to the old build.sh, for the before/after comparison')
p.add_argument('--reference-root', type=Path, help='optional unpacked Ricebox GCC 16.2.0 root')
a = p.parse_args()
baseline = a.baseline.resolve() if a.baseline else None
toolchain = Path(__file__).resolve().parents[1]
ricebox = toolchain.parent
current = toolchain/'build.sh'
tools = ('objdump', 'readelf', 'grep', 'awk')
env = {**os.environ, 'LC_ALL': 'C', 'CFLAGS': ''}
cc = os.environ.get('CC', 'cc')


def run(argv, *, environment=env, status=0):
    result = subprocess.run(argv, env=environment, capture_output=True, timeout=30)
    assert result.returncode == status, (argv, result.returncode, result.stdout, result.stderr)
    return result


sources = ('muk/src/muk.c', 'you/rg/rg.c', 'you/zoxide/zoxide.c', 'otter/src/otter.c')
before_counts = Counter(objdump=1, readelf=1, grep=10, awk=1)
after_counts = Counter(objdump=1, readelf=1, awk=2)
wrapper = f"""#!{sys.executable}
import os, sys
from pathlib import Path
tool = Path(sys.argv[0]).name
with open(os.environ['TOOLCHAIN_TRACE'], 'a') as log:
    log.write(tool + '\\n')
if (report := os.environ.get('REPORT_' + tool)) is not None:
    sys.stdout.buffer.write(Path(report).read_bytes())
    raise SystemExit(int(os.environ.get('STATUS_' + tool, '0')))
os.execv(os.environ['REAL_' + tool], [tool, *sys.argv[1:]])
"""

with tempfile.TemporaryDirectory(prefix='ricebox-toolchain-') as tmp:
    w = Path(tmp)
    wrappers = w/'bin'
    wrappers.mkdir()
    for tool in tools:
        f = wrappers/tool
        f.write_text(wrapper)
        f.chmod(0o755)
    log = w/'trace'
    test_env = {**env, 'TOOLCHAIN_TRACE': str(log), 'PATH': str(wrappers) + os.pathsep + env['PATH']}
    profiles = [('host', cc, {t: shutil.which(t) for t in tools})]
    if a.reference_root:
        root = a.reference_root.resolve()
        gcc = root/'usr/bin/gcc'
        target = run([gcc, '-dumpmachine']).stdout.decode().strip()
        version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
        assert version == '16.2.0', ('wrong pinned compiler', version)
        libexec = root/'usr/libexec/gcc'/target/version
        pinned = w/'gcc-pinned'
        pinned.write_text('#!/bin/sh\nexec ' +
                          shlex.join([str(gcc), f'-B{libexec}/', f'-B{root}/usr/bin/']) + ' "$@"\n')
        pinned.chmod(0o755)
        profiles.append(('gcc16', str(pinned), {t: str(root/'usr/bin'/t) for t in tools}))

    def build(script, source, output, settings, status=0):
        log.write_text('')
        proc = run(['sh', script, source, output], environment=settings, status=status)
        return proc, Counter(log.read_text().splitlines())

    for profile, compiler, programs in profiles:
        assert all(programs.values()), programs
        settings = {**test_env, 'CC': compiler, **{'REAL_' + t: exe for t, exe in programs.items()}}
        for name in sources:
            source = ricebox/name
            output = w/source.stem
            old = None
            if baseline:
                old_call, count = build(baseline, source, output, settings)
                assert count == before_counts, count
                old = output.read_bytes()
            new_call, count = build(current, source, output, settings)
            assert count == after_counts, count
            data = output.read_bytes()
            assert data.startswith(b'\x7fELF\x02\x01') and data[16:20] == b'\x03\x00\x3e\x00'
            if old is not None:
                assert old == data and (old_call.stdout, old_call.stderr) == (new_call.stdout, new_call.stderr), name
            if source.stem == 'otter':
                print(f'{profile} ' + run(['sh', ricebox/'otter/test/otter.sh', output]).stdout.decode().strip())
            print(f'{profile} {source.stem} {hashlib.sha256(data).hexdigest()} {len(data)} bytes')

        # Simulate reports, not executable programs or altered ELF payloads.
        # Compile the same harmless test program even on a rejection.
        probe = w/'probe.c'
        header = (toolchain/'sys.h').as_posix()
        probe.write_text(f"""#define UNIT "probe"
#include "{header}"
static int main_(int argc, char **argv, char **envp) {{
  (void)argv; (void)envp;
  volatile unsigned char bytes[32];
  unsigned i = (unsigned)argc & 31;
  bytes[i] = 0;
  return bytes[i];
}}
""")
        d, h = w/'disassembly', w/'headers'
        good_d = '  e8 00 00 00 00   call 1234 <__stack_chk_fail>\n'
        good_h = ('  Type:                              DYN (Position-Independent Executable file)\n'
                  'GNU_RELRO\nGNU_STACK   RW\n'
                  '0x000000000000001e (FLAGS) BIND_NOW\n'
                  'There are no relocations in this file.\n'
                  '0: 0000000000000000 0 NOTYPE LOCAL DEFAULT UND\n')
        tls = '   mov %fs:0x28,%rax\n'
        bad_symbol = '1: 0000000000000000 0 NOTYPE GLOBAL DEFAULT UND unresolved\n'
        cases = (
            (good_d, good_h + 'not a stack line: RWE\n', 0, 0, 0, ''),
            (tls, good_h, 0, 0, 1, 'no stack protector'),
            (good_d + tls, good_h, 0, 0, 1, 'a read of thread-local storage'),
            (good_d, good_h.replace('DYN', 'EXEC') + 'INTERP\n', 0, 0, 1, 'not position-independent'),
            (good_d, good_h.replace('There are no relocations in this file.', '') + 'INTERP\n',
             0, 0, 1, 'something to relocate'),
            (good_d, good_h + 'INTERP\n(NEEDED)\n', 0, 0, 1, 'asks for a loader'),
            (good_d, good_h + '(NEEDED)\n', 0, 0, 1, 'needs a library'),
            (good_d, good_h.replace('GNU_RELRO', ''), 0, 0, 1, 'not full RELRO'),
            (good_d, good_h.replace('BIND_NOW', '') + bad_symbol, 0, 0, 1, 'not full RELRO'),
            (good_d, good_h.replace('GNU_STACK   RW', 'GNU_STACK   RWE') + bad_symbol,
             0, 0, 1, 'an executable stack'),
            (good_d, good_h.replace('GNU_STACK   RW', 'GNU_STACK\n   RWE'), 0, 0, 1, 'an executable stack'),
            (good_d, good_h + bad_symbol, 0, 0, 1, 'something left undefined'),
            (good_d, good_h, 7, 0, 7, ''),  # complete-looking partial output must not make failure success
            (good_d, good_h, 0, 8, 8, ''),
        )
        for disasm, headers, drc, hrc, status, reason in cases:
            d.write_text(disasm)
            h.write_text(headers)
            opts = {**settings, 'REPORT_objdump': str(d), 'REPORT_readelf': str(h),
                    'STATUS_objdump': str(drc), 'STATUS_readelf': str(hrc)}
            proc, counts = build(current, probe, w/'probe', opts, status)
            assert proc.stdout == b'' and proc.stderr == (f'probe: {reason}\n'.encode() if reason else b''), proc
            if drc or reason in ('no stack protector', 'a read of thread-local storage'):
                assert not counts['readelf'], counts
            if baseline:
                was, _ = build(baseline, probe, w/'probe', opts, status)
                assert (proc.stdout, proc.stderr) == (was.stdout, was.stderr)
        print(f'{profile}: {len(cases)} report/exit-status cases; a successful build uses two filters')
