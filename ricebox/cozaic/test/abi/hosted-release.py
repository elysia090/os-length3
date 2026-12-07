#!/usr/bin/env python3
"""Compile, link, and test pinned, unchanged zlib and inih release sources."""
import argparse
import base64
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import time

INIH_SHA256 = '9c15fa751bb8093d042dae1b9f125eb45198c32c6704cd5481ccde460d4f8151'
PROFILE = '--target=x86_64-linux-musl'


def run(command, cwd, *, env=None, data=None, status=0):
    reply = subprocess.run(command, cwd=cwd, env=env, input=data, timeout=120, capture_output=True)
    if reply.returncode != status:
        raise RuntimeError(f'{shlex.join(map(str, command))}\n{reply.stdout.decode(errors="replace")}'
                           f'{reply.stderr.decode(errors="replace")}')
    return reply.stdout


def extract(archive, digest, destination):
    assert sha256(archive.read_bytes()).hexdigest() == digest, archive
    destination.mkdir()
    run(['tar', '-xf', archive, '--strip-components=1'], destination)


def source_files(directory):
    return {file.relative_to(directory): sha256(file.read_bytes()).digest()
            for file in directory.rglob('*') if file.suffix in ('.c', '.h')}


def make_stamp(directory, names):
    return {name: ((directory / name).stat().st_ino, (directory / name).stat().st_mtime_ns)
            for name in names}


def record_object(manifest, results, directory, name, source, output):
    path = directory / output
    target, deps = path.with_suffix('.d').read_text().rstrip('\n').split(': ', 1)
    assert target == output, target
    dependencies = deps.split()
    assert dependencies[0] == source
    files = [[part, (directory / part).read_bytes().decode('utf-8')] for part in dependencies]
    manifest['objects'].append(dict(name=name, root=source, object=str(path.relative_to(results)),
                                    files=files, dependencies=dependencies, includeRoot='.',
                                    sysroot='root', targetProfile=PROFILE.split('=')[1]))


def add_link(manifest, name, objects, *, flags=(), head=(), tail=(), archive=False,
             args=None, cwd=None, stdin=None, stdout=None):
    link = dict(name=name, objects=objects, flags=flags, head=head, tail=tail, archive=archive, run=args)
    if cwd is not None:
        link['runDirectory'] = cwd
    if stdin is not None:
        link['stdin'] = stdin
    if stdout is not None:
        link['stdout'] = base64.b64encode(stdout).decode('ascii')
    manifest['links'].append(link)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ('compiler', 'reference-root', 'loader', 'zlib-archive', 'inih-archive', 'results'):
        parser.add_argument('--' + field, type=Path, required=True)
    args = parser.parse_args()
    compiler, root, loader, zlib_archive, inih_archive, results = (p.resolve() for p in (
        args.compiler, args.reference_root, args.loader, args.zlib_archive, args.inih_archive, args.results))
    results.mkdir(parents=True, exist_ok=True)
    if any(results.iterdir()):
        parser.error('use an empty results directory')
    pins_file = Path(__file__).resolve().parents[3] / 'distribution/pins/sources.env'
    pins = dict(re.findall(r'^(ZLIB_VERSION|ZLIB_SHA256)=(\S+)$', pins_file.read_text(), re.MULTILINE))
    version = pins['ZLIB_VERSION']

    gcc, make, ld, ar, ranlib, readelf = (root / 'usr/bin' / tool for tool in
                                          ('gcc', 'make', 'ld', 'ar', 'ranlib', 'readelf'))
    library = root / 'usr/lib'
    reference = [gcc, '--sysroot=' + str(root),
                 f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/', f'-B{root}/usr/bin/',
                 '-std=c17', '-pedantic-errors']
    env = dict(os.environ, LC_ALL='C', SOURCE_DATE_EPOCH='0')
    for key in ('CPATH', 'C_INCLUDE_PATH', 'LIBRARY_PATH', 'COMPILER_PATH', 'GCC_EXEC_PREFIX',
                'LD_PRELOAD', 'LD_LIBRARY_PATH', 'MAKEFLAGS', 'GNUMAKEFLAGS', 'MAKEFILES'):
        env.pop(key, None)
    assert run([gcc, '-dumpfullversion'], results, env=env) == b'16.2.0\n'
    assert run([gcc, '-dumpmachine'], results, env=env) == b'x86_64-alpine-linux-musl\n'
    assert run([make, '--version'], results, env=env).startswith(b'GNU Make 4.4.1\n')
    assert b'GNU ld' in run([ld, '--version'], results, env=env)
    assert b'GNU ar' in run([ar, '--version'], results, env=env)
    runtime = subprocess.run([loader], cwd=results, env=env, capture_output=True, timeout=30)
    assert runtime.returncode == 1 and b'musl libc (x86_64)\nVersion 1.2.6\n' in runtime.stderr

    manifest = dict(compiler=str(compiler), linker=str(ld), archiver=str(ar),
                    objects=[], preprocessed=[], rejects=[], links=[])
    oracle, project, inih = (results / subdir for subdir in ('gcc-zlib', 'zlib', 'inih'))
    extract(zlib_archive, pins['ZLIB_SHA256'], oracle)
    extract(zlib_archive, pins['ZLIB_SHA256'], project)
    extract(inih_archive, INIH_SHA256, inih)
    original_zlib, original_ini = source_files(project), source_files(inih)

    configuration = dict(env, CC=shlex.join(map(str, reference)), AR=str(ar), RANLIB=str(ranlib),
                         LDFLAGS='-static')
    (results / 'zlib-configure.log').write_bytes(run(['sh', './configure', '--prefix=/usr', '--static'],
                                                    oracle, env=configuration))
    gcc_tests = run([make, '-j4', 'test'], oracle, env=env)
    assert b'*** zlib test OK ***' in gcc_tests and b'*** zlib 64-bit test OK ***' in gcc_tests
    (results / 'zlib-gcc-test.log').write_bytes(gcc_tests)

    # The upstream configuration is generated against the pinned system
    # headers. Every translation unit and other header keeps its release bytes.
    for file in ('Makefile', 'zconf.h'):
        shutil.copyfile(oracle / file, project / file)
    configured_header = sha256((project / 'zconf.h').read_bytes()).digest()
    shutil.copytree(root / 'usr/include', project / 'root/usr/include', symlinks=True)
    shutil.copytree(root / 'usr/include', inih / 'root/usr/include', symlinks=True)
    target = [compiler, PROFILE, '--sysroot', 'root']
    library_objects = [obj for group in re.findall(r'^OBJ[ZG] = (.+)$',
                       (project / 'Makefile').read_text(), re.MULTILINE) for obj in group.split()]
    tests = ['example.o', 'minigzip.o', 'example64.o', 'minigzip64.o']
    assert len(library_objects) == 15 and len(set(library_objects)) == 15
    (project / 'cozaic-dependencies.mk').write_text('-include $(OBJS:.o=.d) ' +
                                                   ' '.join(Path(x).with_suffix('.d').name for x in tests) + '\n')
    build = [make, '-f', 'Makefile', '-f', 'cozaic-dependencies.mk',
             'CC=' + shlex.join(map(str, target)), 'CFLAGS=-MD', 'ZINC=-I.',
             'AR=' + shlex.join(map(str, (compiler, '--archive', ar, '-o'))), 'ARFLAGS=', 'RANLIB=' + str(ranlib)]
    tracked = [*library_objects, *tests, 'libz.a']
    (results / 'zlib-make-build.log').write_bytes(run([*build, '-j4', 'libz.a', *tests], project, env=env))
    expected_members = run([ar, 't', 'libz.a'], project, env=env).decode().splitlines()
    assert expected_members == library_objects
    before = make_stamp(project, tracked)
    run([*build, '-q', 'libz.a', *tests], project, env=env)
    assert make_stamp(project, tracked) == before
    # C7 requires a dependency reported by the compiler, not a hand-written
    # dependency in the upstream Makefile. Only the four consumers rebuild.
    header = project / 'inflate.h'
    timestamp = time.time_ns()
    os.utime(header, ns=(timestamp, timestamp))
    (results / 'zlib-make-rebuild.log').write_bytes(run([*build, '-j4', 'libz.a', *tests], project, env=env))
    after = make_stamp(project, tracked)
    rebuilt = {name for name in tracked if before[name] != after[name]}
    assert rebuilt == {'infback.o', 'inffast.o', 'inflate.o', 'inftrees.o', 'libz.a'}, rebuilt
    run([*build, '-q', 'libz.a', *tests], project, env=env)
    assert make_stamp(project, tracked) == after

    static_flags = ('-static', '--fatal-warnings')
    static_head = tuple(str(library / x) for x in ('crt1.o', 'crti.o'))
    static_tail = tuple(str(library / x) for x in ('libc.a', 'crtn.o'))
    pie_flags = ('-pie', '--dynamic-linker', str(loader), '-rpath', '$ORIGIN', '--fatal-warnings')
    pie_head = tuple(str(library / x) for x in ('Scrt1.o', 'crti.o'))
    pie_tail = (str(loader), str(library / 'crtn.o'))
    soname = 'libz.so.1'
    shared_flags = ('-shared', '--soname', soname, '--no-undefined', '--fatal-warnings',
                    '--version-script', str(project / 'zlib.map'))

    def link(directory, flags, name, head, inputs, tail):
        run([compiler, '--link', ld, *flags, '-o', name, *head, *inputs, *tail], directory, env=env)

    for module in library_objects:
        record_object(manifest, results, project, Path(module).stem, Path(module).with_suffix('.c').name, module)
    for tool in ('example', 'minigzip'):
        record_object(manifest, results, project, 'zlib-' + tool, 'test/' + tool + '.c', tool + '.o')
    objects = [Path(x).stem for x in library_objects]
    add_link(manifest, 'libz.a', objects, archive=True)
    link(project, shared_flags, soname, (), library_objects, (str(loader),))
    dynamic = run([readelf, '-d', soname], project, env=env)
    versions = run([readelf, '--version-info', soname], project, env=env)
    assert b'(SONAME)' in dynamic and b'[libz.so.1]' in dynamic and b'ZLIB_1.2' in versions
    add_link(manifest, soname, objects, flags=shared_flags, tail=(str(loader),))

    for object_name in tests:
        executable = Path(object_name).stem
        link(project, static_flags, executable, static_head, (object_name, 'libz.a'), static_tail)
    for tool in ('example', 'minigzip'):
        link(project, pie_flags, tool + 'sh', pie_head, (tool + '.o', soname), pie_tail)
        needed = run([readelf, '-d', tool + 'sh'], project, env=env)
        assert b'(NEEDED)' in needed and b'[libz.so.1]' in needed
    run([*build, '-q', 'static', 'all64'], project, env=env)
    native_tests = run([*build, 'test'], project, env=env)
    assert b'*** zlib test OK ***' in native_tests and b'*** zlib 64-bit test OK ***' in native_tests
    assert make_stamp(project, tracked) == after
    (results / 'zlib-cozaic-test.log').write_bytes(native_tests)

    sample = ('zlib hosted C17 round trip\n' * 1024) + ''.join(map(chr, range(128)))
    gcc_example = run([oracle / 'example', 'hosted-example'], oracle, env=env)
    for suffix, lib, flags, head, tail in (
        ('', 'libz.a', static_flags, static_head, static_tail),
        ('sh', soname, pie_flags, pie_head, pie_tail),
    ):
        path = 'example' + suffix
        assert run([project / path, 'hosted-example'], project, env=env) == gcc_example
        add_link(manifest, path, ('zlib-example', lib), flags=flags, head=head, tail=tail,
                 args=['chrome-example'], stdout=gcc_example)
        path = 'minigzip' + suffix
        packed = run([project / path], project, env=env, data=sample.encode())
        assert run([project / path, '-d'], project, env=env, data=packed) == sample.encode()
        assert run([oracle / 'minigzip', '-d'], oracle, env=env, data=packed) == sample.encode()
        add_link(manifest, path, ('zlib-minigzip', lib), flags=flags, head=head, tail=tail,
                 args=[], stdin=sample, stdout=packed)

    ini_sources = [('ini.c', 'ini.o'), ('tests/unittest.c', 'unittest.o')]
    for source, name in ini_sources:
        run([*target, '-I.', '-c', '-MD', source, '-o', name], inih, env=env)
        record_object(manifest, results, inih, Path(name).stem, source, name)
    run([*reference, '-static', '-I.', 'ini.c', 'tests/unittest.c', '-o', 'gcc-unittest'], inih, env=env)
    link(inih, static_flags, 'inih-unittest', static_head, ('ini.o', 'unittest.o'), static_tail)
    baseline = (inih / 'tests/baseline_multi.txt').read_bytes()
    assert run([inih / 'gcc-unittest'], inih / 'tests', env=env) == baseline
    assert run([inih / 'inih-unittest'], inih / 'tests', env=env) == baseline
    add_link(manifest, 'inih-unittest', ('ini', 'unittest'), flags=static_flags, head=static_head,
             tail=static_tail, args=[], cwd='inih/tests', stdout=baseline)

    assert all(sha256((project / path).read_bytes()).digest() == digest
               for path, digest in original_zlib.items() if path != Path('zconf.h'))
    assert sha256((project / 'zconf.h').read_bytes()).digest() == configured_header
    assert all(sha256((inih / path).read_bytes()).digest() == digest for path, digest in original_ini.items())
    (results / 'manifest.json').write_text(json.dumps(manifest) + '\n')
    print(f'PASS zlib {version} stock Make static and 64-bit tests, explicit versioned shared link, '
          'no-op and selective dependency rebuild, and inih r62 upstream unit output')
    print(f'PASS {len(manifest["objects"])} objects and {len(manifest["links"])} link plans ready for Chrome')


if __name__ == '__main__':
    main()
