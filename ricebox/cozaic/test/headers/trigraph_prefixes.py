#!/usr/bin/env python3
"""C17 raw question pairs, actual UAPI frontier, and compiled ELF controls."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess

p = argparse.ArgumentParser(description=__doc__)
for name in ('compiler', 'baseline', 'reference-root', 'results'):
    p.add_argument('--'+name, type=Path, required=True)
a = p.parse_args()
cc, old, root, out = (getattr(a, k).resolve()
                      for k in ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir()
env = {k: v for k, v in os.environ.items() if k not in (
    'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES',
    'MAKEFLAGS', 'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
empty = {**env, 'PATH': ''}
gcc = root/'usr/bin/gcc'
target = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{target}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
pp = ['-E', '-P', 'unit.c']
obj = ['-MMD', '-c', 'unit.c']
trigraph = b'trigraph sequences are not supported'
literal = b'/* probe ??'
unit = b'int value(void){return 17;}\n'

def run(cmd, cwd, status=0, *, cozaic=False):
    r = subprocess.run([str(x) for x in cmd], cwd=cwd, env=empty if cozaic else env,
                       timeout=20, capture_output=True)
    assert r.returncode == status and (status == 0 or not r.stdout), (cmd, r.returncode, r.stdout, r.stderr)
    return r

def error(data, at, reason=trigraph):
    return b'unit.c:%d:%d: error: %s\n' % (
        1+data[:at].count(b'\n'), at-data.rfind(b'\n', 0, at), reason)

def stamp(path):
    s = path.stat()
    return (path.read_bytes(), s.st_ino, s.st_mtime_ns, s.st_ctime_ns)

def pin(name, digest):
    data = (root/'usr/include'/name).read_bytes()
    assert sha256(data).hexdigest() == digest
    return data

def source(where, name, data):
    path = where/name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)

def pair(which, cwd, flags=pp, status=0):
    return run([which, *flags], cwd, status, cozaic=True)

def link_and_run(where, names, executable):
    run([*ref, '-static', '-no-pie', '-Wl,-z,text', *names, '-o', executable], where)
    return run([where/executable], where).stdout

assert run([gcc, '-dumpmachine'], out).stdout == target.encode()+b'\n'
assert run([gcc, '-dumpfullversion'], out).stdout == b'16.2.0\n'

matrix = []
work = out/'matrix'
tails = b"=/'()!<>-"
for suffix in range(32, 127):
    data = literal+bytes([suffix])+b' rest */\n'+unit
    source(work, 'unit.c', data)
    diagnostic = error(data, len(literal)-2)
    assert pair(old, work, status=1).stderr == diagnostic
    if suffix in tails:
        assert pair(cc, work, status=1).stderr == diagnostic
    else:
        assert pair(cc, work).stdout == data
        assert run([*ref, *pp], work).stdout == unit
    matrix.append({'suffix': suffix, 'trigraph': suffix in tails})
assert sum(r['trigraph'] for r in matrix) == 9

for name, entry in [('lf', b'// ??\n'), ('crlf', b'// ??\r\n'), ('eof', b'// ??')]:
    data = unit+entry
    source(work, 'unit.c', data)
    assert pair(old, work, status=1).stderr == error(data, len(unit)+3)
    # The last case exercises the existing no-final-newline driver extension.
    assert pair(cc, work).stdout == (data if data.endswith(b'\n') else data+b'\n')
    assert run([*ref, *pp], work).stdout == unit
    matrix.append({'case': name, 'trigraph': False})

full = out/'pristine'
pins = {
    'linux/pmu.h': '3b8cc30fb9a133d9b258db744c3959a48b126d2c631fc1b39dce9ea6d8815bc1',
    'linux/ioctl.h': 'ba73b5892de6605e6c40b151820e367dfcb98cbdb3f8f468c5ef2bd8437df873',
    'asm/ioctl.h': '9c6ca9e365296a6b66747cbebdcf76972b8cce7aab91e55bf4ab1f3581df9c2a',
    'asm-generic/ioctl.h': 'c61365a9b4282a9ac583ce3d417e09e8dfce75458b64d45179640c82eafa7eed',
}
for name, digest in pins.items():
    source(full, 'inc/'+name, pin(name, digest))
body = (b'int value(void){return PMU_DRIVER_VERSION*100+PMU_INT_WAITING_CHARGER*10'
        b'+PMU_INT_AUTO_SRQ_POLL;}\n')
expected_body = b'int value(void){return 2*100+0x01*10+0x02;}\n'
driver = b'int value(void); int main(void){return value()!=212;}\n'
source(full, 'unit.c', b'#include <linux/pmu.h>\n'+body)
source(full, 'driver.c', driver)
pre = b'inc/linux/pmu.h:70:41: error: '+trigraph+b'\n'
frontier = (b'inc/asm-generic/ioctl.h:103:23: error: grouped object macro requires '
            b'one parenthesized integer or a bounded (-N-M) replacement\n')
for flags in (pp, obj):
    assert pair(old, full, ['-I', 'inc', *flags], 1).stderr == pre
    assert pair(cc, full, ['-I', 'inc', *flags], 1).stderr == frontier
    assert not (full/'unit.o').exists() and not (full/'unit.d').exists()
assert run([*ref, '-I', 'inc', *pp], full).stdout.endswith(expected_body)
assert link_and_run(full, ['-I', 'inc', 'unit.c', 'driver.c'], 'gcc-only') == b''

excerpt = b''.join(row for row in (full/'inc/linux/pmu.h').read_bytes().splitlines(keepends=True)
                   if row.startswith((b'#define PMU_DRIVER_VERSION', b'#define PMU_INT_WAITING_CHARGER',
                                      b'#define PMU_INT_AUTO_SRQ_POLL')))
assert excerpt.count(b'#define') == 3 and excerpt.count(b'???') == 2
happy = []
for line, newline in [('lf', b'\n'), ('crlf', b'\r\n')]:
    where = out/('constants-'+line)
    h = 'local/pmu-constants.h'
    source(where, 'unit.c', (b'#include "'+h.encode()+b'"\n'+body).replace(b'\n', newline))
    source(where, 'driver.c', driver)
    data = excerpt.replace(b'\n', newline)
    source(where, h, data.replace(b'???', b'---'))
    clean = pair(old, where).stdout
    pair(old, where, obj)
    keep = (where/'unit.o').read_bytes()
    deps = ('unit.o: unit.c '+h+'\n').encode()
    source(where, h, data)
    assert b':2:41: error: '+trigraph in pair(old, where, status=1).stderr
    assert pair(cc, where).stdout == clean
    assert run([*ref, *pp], where).stdout == expected_body
    pair(cc, where, obj)
    assert (where/'unit.o').read_bytes() == keep and (where/'unit.d').read_bytes() == deps
    assert link_and_run(where, ['unit.o', 'driver.c'], 'cozaic-mixed') == b''
    happy.append({'case': 'constants-'+line, 'result': 212, 'object': sha256(keep).hexdigest()})

where = out/'quoted'
base = b'int check(const char *); int value(void){return check("'
suffix = b'");}\n'
source(where, 'unit.c', base+b'x\\?\\?a\\?\\?\\?~'+suffix)
pair(old, where, obj)
equal_object = (where/'unit.o').read_bytes()
quoted = base+b'x??a???~'+suffix
source(where, 'unit.c', quoted)
assert pair(cc, where).stdout == quoted
assert run([*ref, *pp], where).stdout == quoted
pair(cc, where, obj)
assert (where/'unit.o').read_bytes() == equal_object
source(where, 'driver.c', b'int value(void); int check(const char *p){return p[0]!=120 || p[1]!=63 '
       b'|| p[2]!=63 || p[3]!=97 || p[4]!=63 || p[5]!=63 || p[6]!=63 || p[7]!=126 || p[8]!=0;}\n'
       b'int main(void){return value();}\n')
assert link_and_run(where, ['unit.o', 'driver.c'], 'cozaic-mixed') == b''
assert link_and_run(where, ['unit.c', 'driver.c'], 'gcc-only') == b''
happy.append({'case': 'quoted', 'object': sha256(equal_object).hexdigest()})

paths = [where/'unit.o', where/'unit.d']
held = [stamp(f) for f in paths]
bad = []
for mode, newline in [('lf', b'\n'), ('crlf', b'\r\n')]:
    fixtures = [
        ('prior-include', b'#include "missing.h"\n// ??/ had to reject\n', b'??/', 0, trigraph),
        ('skipped', b'#if 0\n/* ??< */\n#endif\n', b'??<', 0, trigraph),
        ('quoted', base+b'??='+suffix, b'??=', 0, trigraph),
        ('overlap-one', b'// ???=\n', b'???=', 1, trigraph),
        ('overlap-two', b'// ????/\n', b'????/', 2, trigraph),
        ('nul-after-nontrigraph', b'/* ??a \0 */\n', b'\0', 0, b'source must be non-NUL ASCII'),
        ('nonascii-after-nontrigraph', b'/* ??a \xff */\n', b'\xff', 0, b'source must be non-NUL ASCII'),
        ('cr-after-nontrigraph', b'/* ??a \r */\n', b'\r', 0, b'only LF or CRLF source lines are supported'),
    ]
    for idx, (label, data, location, bias, reason) in enumerate(fixtures):
        data = data.replace(b'\n', newline)
        expected = error(data, data.index(location)+bias, reason)
        source(where, 'unit.c', data)
        for flags in (pp, obj):
            assert pair(cc, where, flags, 1).stderr == expected
            if idx < 3:
                assert pair(old, where, flags, 1).stderr == expected
            assert [stamp(f) for f in paths] == held
        bad.append({'case': label+'-'+mode, 'diagnostic': expected.decode().strip()})
source(where, 'unit.c', quoted)
pair(cc, where, obj)
assert [f.read_bytes() for f in paths] == [stamp_[0] for stamp_ in held]

report = {'matrix': matrix, 'full_before': pre.decode().strip(), 'full_after': frontier.decode().strip(),
          'full_reference_typed_result': 212, 'pins': pins, 'accepted_objects': happy, 'refusals': bad,
          'outputs_held_and_restored': True}
(out/'manifest.json').write_text(json.dumps(report, indent=2)+'\n')
print('PASS 95 printable tails + LF/CRLF/EOF; 16 raw error/retention probes; '
      'pristine PMU frontier, 3 mixed GCC links and 2 all-GCC links')
