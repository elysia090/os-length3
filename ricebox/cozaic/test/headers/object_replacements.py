#!/usr/bin/env python3
"""Object replacement lists with calls, pinned PMU, and owned results."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile


parser = argparse.ArgumentParser(description=__doc__)
for key in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+key, type=Path, required=True)
args = parser.parse_args()
co, old, root, out = (getattr(args, key).resolve() for key in
                      ('compiler', 'baseline', 'reference_root', 'results'))
out.mkdir(parents=True, exist_ok=True)
env = {key: value for key, value in os.environ.items() if key not in (
    'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES',
    'MAKEFLAGS', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEFILES', 'MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH': ''}
gcc, make = (root/'usr/bin'/name for name in ('gcc', 'make'))
target = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{target}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
pp, obj = ['-E', '-P', 'unit.c'], ['-c', '-MMD', 'unit.c']
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(args, cwd, status=0, env_=env):
    result = subprocess.run(args, cwd=cwd, env=env_, capture_output=True, timeout=30)
    assert result.returncode == status, (args, result.returncode, result.stdout, result.stderr)
    if status:
        assert not result.stdout, (args, result.stdout)
    return result


def write(cwd, files):
    for name, data in files.items():
        path = cwd/name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(data)


def inputs(files, **options):
    return dict(files=[[name, data.decode('ascii')] for name, data in files.items()], **options)


def site(file, data, at):
    return dict(file=file, line=data[:at].count(b'\n')+1, column=at-data.rfind(b'\n', 0, at))


def save_object(name, cwd, files, **options):
    artifact = name+'.o'
    (out/artifact).write_bytes((cwd/'unit.o').read_bytes())
    manifest['objects'].append(dict(name=name, object=artifact, dependencies=list(files), **inputs(files, **options)))


def save_pp(name, text, files, offsets=(), locations=(), **options):
    manifest['preprocessed'].append(dict(name=name, text=text.decode('ascii'), dependencies=list(files),
        offsets=list(offsets), locations=list(locations), **inputs(files, **options)))


def stamp(path):
    st = path.stat()
    return path.read_bytes(), st.st_ino, st.st_mtime_ns


lex = re.compile(
    rb'(?:u8|[LuU])?"(?:[^"\\\n]|\\.)*"|[LuU]?\'(?:[^\'\\\n]|\\.)*\'|'
    rb'/\*[\s\S]*?\*/|//[^\n]*|'
    rb'[A-Za-z_][A-Za-z_0-9]*|(?:[0-9]|\.[0-9])(?:[EePp][+-]|[A-Za-z0-9_.])*|'
    rb'%:%:|<<=|>>=|\.\.\.|->|\+\+|--|<<|>>|<=|>=|==|!=|&&|\|\||'
    rb'[+\-*/%&^|]=|##|<:|:>|<%|%>|%:|\S'
)


def tokens(text):
    return [t for t in lex.findall(text) if not t.startswith((b'/*', b'//'))]


def compare_pp(cwd, include=()):
    output = run([co, *include, *pp], cwd, env_=strict)
    gcc_pp = run([*ref, *include, *pp], cwd)
    assert not output.stderr and not gcc_pp.stderr
    assert tokens(output.stdout) == tokens(gcc_pp.stdout), (output.stdout[-512:], gcc_pp.stdout[-512:])
    return output.stdout


assert run([gcc, '-dumpmachine'], out).stdout == target.encode()+b'\n'
assert run([gcc, '-dumpfullversion'], out).stdout == b'16.2.0\n'
assert run([make, '--version'], out).stdout.startswith(b'GNU Make 4.4.1\n')
pins = {
    'linux/pmu.h': '3b8cc30fb9a133d9b258db744c3959a48b126d2c631fc1b39dce9ea6d8815bc1',
    'linux/ioctl.h': 'ba73b5892de6605e6c40b151820e367dfcb98cbdb3f8f468c5ef2bd8437df873',
    'asm/ioctl.h': '9c6ca9e365296a6b66747cbebdcf76972b8cce7aab91e55bf4ab1f3581df9c2a',
    'asm-generic/ioctl.h': 'c61365a9b4282a9ac583ce3d417e09e8dfce75458b64d45179640c82eafa7eed',
}
headers = {}
for name, digest in pins.items():
    data = (root/'usr/include'/name).read_bytes()
    assert hashlib.sha256(data).hexdigest() == digest, name
    headers['inc/'+name] = data
inc = ('-I', 'inc')
include = b'#include <linux/pmu.h>\n#include <linux/pmu.h>\n'
sleep = b'unsigned request0(void){return PMU_IOC_SLEEP;}\n'
requests = [
    ('SLEEP', 0x4200), ('GET_BACKLIGHT', 0x80084201), ('SET_BACKLIGHT', 0x40084202),
    ('GET_MODEL', 0x80084203), ('HAS_ADB', 0x80084204), ('CAN_SLEEP', 0x80084205),
    ('GRAB_BACKLIGHT', 0x80084206),
]
frontier = (b'inc/linux/pmu.h:127:24: error: macro value must be a single integer '
            b'or identifier token, or empty\n')
with tempfile.TemporaryDirectory(prefix='cozaic-object-lists-') as temp:
    cwd = Path(temp)
    for label, ending in (('lf', b'\n'), ('crlf', b'\r\n')):
        # Keep the original packed UAPI bytes in both runs.
        c = {'unit.c': (include+sleep).replace(b'\n', ending), **headers}
        write(cwd, c)
        assert run([old, *inc, *pp], cwd, 1, strict).stderr == frontier
        candidate = compare_pp(cwd, inc)
        run([co, *inc, *obj], cwd, env_=strict)
        run([*ref, *inc, '-c', 'unit.c', '-o', 'ref.o', '-MMD', '-MF', 'ref.d', '-MT', 'unit.o'], cwd)
        dependencies = ('unit.o: '+' '.join(c)+'\n').encode()
        assert (cwd/'unit.d').read_bytes() == dependencies
        gcc_deps = (cwd/'ref.d').read_bytes().replace(b'\\\n', b' ').split()
        assert gcc_deps == dependencies.split(), gcc_deps
        write(cwd, {'flat.c': candidate,
                    'driver.c': b'unsigned request0(void); int main(void){return request0()!=0x4200u;}\n'})
        run([old, '-c', 'flat.c'], cwd, env_=strict)
        assert (cwd/'unit.o').read_bytes() == (cwd/'flat.o').read_bytes()
        for binary in ('unit.o', 'ref.o'):
            run([*ref, '-static', '-no-pie', 'driver.c', binary, '-o', 'check'], cwd)
            run([cwd/'check'], cwd)
        save_object(label+'-pristine-pmu-sleep', cwd, c, includeRoot='inc')

        signatures = ''.join(f'unsigned request{i}(void);\n' for i in range(len(requests)))
        values = ' || '.join(f'request{i}()!=0x{value:x}u' for i, (_,value) in enumerate(requests))
        declarations = ''.join(f'unsigned request{i}(void){{return PMU_IOC_{name};}}\n'
                               for i,(name,_) in enumerate(requests)).encode()
        all_macros = {'unit.c': (b'typedef unsigned long size_t;\n'+include+declarations).replace(b'\n', ending),
                      **headers}
        write(cwd, all_macros)
        text = compare_pp(cwd, inc)
        # The remaining requests use sizeof. Compile both preprocessing
        # outputs with the independent C compiler at this boundary.
        write(cwd, {'full.i': text, 'driver.c': (signatures+f'int main(void){{return {values};}}\n').encode()})
        run([*ref, '-x', 'cpp-output', '-c', 'full.i', '-o', 'expanded.o'], cwd)
        run([*ref, *inc, '-c', 'unit.c', '-o', 'reference.o'], cwd)
        for binary in ('expanded.o', 'reference.o'):
            run([*ref, '-static', '-no-pie', 'driver.c', binary, '-o', 'check'], cwd)
            run([cwd/'check'], cwd)
        needle = b"('B')"
        at = text.index(needle)+1
        raw = all_macros['unit.c']
        save_pp(label+'-all-pmu-requests', text, all_macros, [at],
                [site('unit.c', raw, raw.index(b'PMU_IOC_SLEEP;'))], includeRoot='inc')

    text_case = (b'#define TAKE(a) a\n#define RAW(a) #a\n#define FWD(a) RAW(a)\n#define CAT(a,b) a##b\n'
                 b'#define VALUE 2\n#define REC TAKE(NEXT)\n#define NEXT REC\n'
                 b'#define LIST TAKE(17) + VAL ## UE\n#define LINK LIST\n'
                 b'RAW(LIST) FWD(LIST) FWD(LINK) CAT(pre_,LIST)\n'
                 b'REC NEXT TAKE(REC) TAKE(NEXT)\n'
                 b'#undef VALUE\n#define VALUE 5\nLIST\n'
                 b'#define A TAKE(B)\n#define B TAKE(A)\nA B\n')
    write(cwd, {'unit.c': text_case})
    text = compare_pp(cwd)
    assert tokens(text) == [b'"LIST"', b'"17 + 2"', b'"17 + 2"', b'pre_LIST', b'REC', b'NEXT',
                            b'REC', b'NEXT', b'17', b'+', b'5', b'A', b'B']
    save_pp('raw-expanded-paste-and-disable', text, {'unit.c': text_case})

    files = {'unit.c': b'#include "local/witness.h"\nint result(void){return BRIDGE;}\n',
             'local/witness.h': b'#define SPARE 0\n#define V 9\n#define CALL APPLY(V) + 4\n'
                                b'#define CALL APPLY(V) /* gap\n*/ + 4 /* tail */\n'
                                b'#undef SPARE\n#define APPLY(x) (2*(x))\n#define BRIDGE CALL\n'}
    write(cwd, files)
    compare_pp(cwd)
    run([co, *obj], cwd, env_=strict)
    deps = b'unit.o: unit.c local/witness.h\n'
    assert (cwd/'unit.d').read_bytes() == deps
    save_object('redefinition-and-table-compaction', cwd, files)
    held = [stamp(cwd/p) for p in ('unit.o','unit.d')]
    for name, data, mark, reason in (
        ('redefinition-gap', b'#define A F(7)\n#define A F /**/(7)\n', b'A F /**/',
         'conflicting macro definition'),
        ('bad-arity', b'#define F(a,b) a+b\n#define OBJ F(1)\n/* gap\n*/ OBJ\n', b'OBJ\n',
         'too few function macro arguments'),
        ('bad-paste', b'#define F(a) a\n#define OBJ F(1) + ## /\nOBJ\n', b'OBJ\n',
         'macro token paste must form exactly one preprocessing token'),
        ('mixed-cursor', b'#define TAKE(x) x\n#define F(x) x\n#define OBJ TAKE(F)\nOBJ(7)\n', b'OBJ(7)',
         'function macro invocation crossing a replacement boundary is unsupported'),
        ('condition-cursor', b'#define F(x) x\n#define OBJ F(1)\n#if OBJ\n#endif\n', b'OBJ\n',
         'object macro replacement lists in preprocessing conditions are unsupported'),
        ('template-capacity', b'#define OBJ F('+b' '.join([b'1']*158)+b')\n', b'F(',
         'object macro template capacity exceeded'),
    ):
        write(cwd, {'unit.c': data})
        location = site('unit.c', data, data.index(mark))
        expected = f'unit.c:{location["line"]}:{location["column"]}: error: {reason}\n'.encode()
        for flags in (pp, obj):
            assert run([co, *flags], cwd, 1, strict).stderr == expected, name
            assert [stamp(cwd/p) for p in ('unit.o','unit.d')] == held
        manifest['rejects'].append(dict(name=name, diagnostic={**location, 'reason': reason},
                                       **inputs({'unit.c': data})))
    capacity = b'#define OBJ F('+b' '.join([b'1']*157)+b')\n#ifdef OBJ\nadmitted\n#endif\n'
    write(cwd, {'unit.c': capacity})
    assert compare_pp(cwd).split() == [b'admitted']

    write(cwd, {**files, 'driver.c': (
        b'int result(void), other(void); int main(int argc,char **argv){(void)argv;'
        b'return result()!=(argc==1?22:24)||other()!=66;}\n'),
        'other.c': b'int other(void){return 66;}\n',
        'Makefile': (
            b'check: unit.o driver.o other.o\n\t$(REF) -static -no-pie $^ -o $@\n'
            b'unit.o: unit.c\n\t$(CO) -c -MMD $<\n'
            b'driver.o: driver.c\n\t$(REF) -c $< -o $@\n'
            b'other.o: other.c\n\t$(REF) -c $< -o $@\n-include unit.d\n')})
    # Give Make a clean output directory while preserving the failure
    # witnesses until their checks have completed.
    make_dir = cwd/'make'
    make_dir.mkdir()
    names = (*files, 'driver.c', 'other.c', 'Makefile')
    write(make_dir, {n: (cwd/n).read_bytes() for n in names})
    cmd = [make, '-rR', '--no-print-directory', 'check', 'CO='+str(co), 'REF='+shlex.join(map(str,ref))]
    run(cmd, make_dir)
    run([make_dir/'check'], make_dir)
    run([*cmd, '-q'], make_dir)
    products = ('unit.o', 'unit.d', 'driver.o', 'other.o', 'check')
    epoch = 1700000000
    for name in names:
        os.utime(make_dir/name, (epoch,epoch))
    for name in products:
        os.utime(make_dir/name, (epoch+1,epoch+1))
    prior = {name: stamp(make_dir/name) for name in products}
    header = make_dir/'local/witness.h'
    header.write_bytes(header.read_bytes().replace(b'#define V 9', b'#define V 10'))
    os.utime(header, (epoch+2,epoch+2))
    run([*cmd, '-q'], make_dir, status=1)
    run(cmd, make_dir)
    run([make_dir/'check', 'edit'], make_dir)
    run([*cmd, '-q'], make_dir)
    assert (make_dir/'unit.d').read_bytes() == deps
    assert {n for n in products if stamp(make_dir/n)!=prior[n]} == {'unit.o','unit.d','check'}

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print('PASS pristine linux/pmu.h, all 7 GCC request values, shared rescan, and a selective Make rebuild')
