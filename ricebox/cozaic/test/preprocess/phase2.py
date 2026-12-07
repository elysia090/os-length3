#!/usr/bin/env python3
"""Check C17 phase-2 output, physical locations, and owned artifacts."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


parser = argparse.ArgumentParser(description=__doc__)
for name in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--' + name, type=Path, required=True)
args = parser.parse_args()
compiler, baseline, root, results = (getattr(args, name).resolve() for name in
                                    ('compiler', 'baseline', 'reference_root', 'results'))
results.mkdir(parents=True, exist_ok=True)
env = {key: value for key, value in os.environ.items() if key not in
       ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES',
        'MAKEFLAGS', 'MAKEFILES', 'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES')}
env.update(LC_ALL='C', SOURCE_DATE_EPOCH='1700000000')
strict = {**env, 'PATH': ''}
gcc = root/'usr/bin/gcc'
triplet = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{triplet}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
root_name = 'unit.c'
pp = ['-E', '-P', root_name]
obj = ['-c', '-MMD', root_name]
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(command, cwd, status=0, settings=env):
    result = subprocess.run(command, cwd=cwd, env=settings, capture_output=True, timeout=20)
    assert result.returncode == status, (command, cwd, result.returncode, result.stdout, result.stderr)
    if not status:
        assert not result.stderr, (command, cwd, result.stderr)
    return result


def cli(tool, command, cwd, status=0):
    return run([tool, *command], cwd, status, strict)


def files_for_worker(files):
    return [[name, value.decode('ascii')] for name, value in files.items()]


def object_record(name, files, cwd, deps):
    binary = name + '.o'
    (results/binary).write_bytes((cwd/'unit.o').read_bytes())
    manifest['objects'].append(dict(name=name, files=files_for_worker(files),
                                    object=binary, dependencies=deps))


def stamp(path):
    st = path.stat()
    return path.read_bytes(), st.st_ino, st.st_mtime_ns


def pad_with_splices(data, size):
    pairs, extra = divmod(size-len(data), 2)
    return b'\\\n'*pairs + b'\n'*extra + data


assert run([gcc, '-dumpfullversion'], results).stdout == b'16.2.0\n'
assert run([gcc, '-dumpmachine'], results).stdout == triplet.encode() + b'\n'
source = (b'#define CAT(a,b) a##b\n'
          b'#define ADD(amount) ((amount)+21UL)\n'
          b"#if '\\x41' == 65 && 2U << 1 == 4U\n"
          b'unsigned long /* words */ CAT(pro,be)(void){return ADD(3UL);}\n'
          b'#endif\n')
driver = 'unsigned long probe(void); int main(void){return probe()!=24UL;}\n'
count = 0
with tempfile.TemporaryDirectory(prefix='cozaic-phase2-') as scratch:
    work = Path(scratch)
    unit = work/root_name
    (work/'driver.c').write_text(driver)
    for label, newline in [('lf', b'\n'), ('crlf', b'\r\n')]:
        physical = source.replace(b'\n', newline)
        unit.write_bytes(physical)
        canonical = cli(baseline, pp, work).stdout
        cli(baseline, obj, work)
        expected = (work/'unit.o').read_bytes()
        sample = {physical.index(word)+left for word,left in
                  [(b'define', 2), (b'##', 1), (b'\\x41', 3), (b'&&', 1),
                   (b'<<', 1), (b'/*', 1), (b'*/', 1), (b'amount', 3), (b'21UL', 1)]}
        # Exercise each byte boundary of the program, including both sides
        # of token boundaries. A physical CRLF is itself one line ending.
        for at in range(len(physical)):
            if physical[max(0, at-1):at+1] == b'\r\n':
                continue
            spliced = physical[:at] + b'\\'+newline + physical[at:]
            unit.write_bytes(spliced)
            assert cli(compiler, pp, work).stdout == canonical, (label, at)
            cli(compiler, obj, work)
            assert (work/'unit.o').read_bytes() == expected, (label, at)
            assert (work/'unit.d').read_bytes() == b'unit.o: unit.c\n'
            if at in sample:
                object_record(label+'-'+str(at), {root_name: spliced}, work, [root_name])
            count += 1
        # GCC is an independent frontend in a mixed link with Cozaic's object.
        all_cuts = sorted(sample)
        boundaries = [0, *all_cuts, len(physical)]
        spliced = (b'\\'+newline).join(physical[a:b] for a,b in zip(boundaries, boundaries[1:]))
        unit.write_bytes(spliced)
        cli(compiler, obj, work)
        assert (work/'unit.o').read_bytes() == expected
        run([*ref, '-c', root_name, '-o', 'gcc.o'], work)
        for name in ('unit', 'gcc'):
            run([*ref, '-static', '-no-pie', 'driver.c', name+'.o', '-o', name+'-check'], work)
            run([work/(name+'-check')], work)

    # The physical sequence manufactured by deleting a cut must not be
    # reinterpreted by phase 1 or deleted again by phase 2.
    quoted = b'#define TEXT "x?\\\n?=y"\nTEXT\n'
    unit.write_bytes(quoted)
    assert cli(compiler, pp, work).stdout.strip() == b'"x??=y"'
    assert run([*ref, *pp], work).stdout.strip() == b'"x??=y"'
    comment = b'// double backslash '+b'\\\\\n\n'+b'#define KEPT 4\nKEPT\n'
    unit.write_bytes(comment)
    assert cli(compiler, pp, work).stdout.splitlines()[-1] == b'4'
    assert run([*ref, *pp], work).stdout.strip() == b'4'

    header = 'local/value.h'
    inputs = {root_name: b'#incl\\\nude "local/va\\\nlue.h"\nun\\\nsigned long probe(void){return VA\\\nLUE;}\n',
              header: b'#define VA\\\r\nLUE 2\\\n4u\n'}
    (work/'local').mkdir()
    for name, value in inputs.items():
        (work/name).write_bytes(value)
    cli(compiler, obj, work)
    assert (work/'unit.d').read_bytes() == b'unit.o: unit.c local/value.h\n'
    expanded = cli(compiler, pp, work).stdout
    origin = expanded.index(b'24u')+2
    literal = expanded.index(b'unsigned')+2
    object_record('include', inputs, work, [root_name, header])
    manifest['preprocessed'].append(dict(name='expansion-origin', files=files_for_worker(inputs),
        text=expanded.decode('ascii'), dependencies=[root_name, header], offsets=[literal, origin],
        locations=[dict(file=root_name, line=5, column=1), dict(file=root_name, line=5, column=32)]))

    file_limit = 128*1024
    last_header = 'last.h'
    last_include = b'#include "last.h"'
    at_limit = {
        root_name: pad_with_splices(b'#include "local/value.h"\n'+last_include+
                                   b'\nunsigned long probe(void){return VALUE;}\n', file_limit),
        header: pad_with_splices(b'#define VALUE 25u\n', file_limit-1),
        last_header: b'\n',
    }
    for name, data in at_limit.items():
        (work/name).write_bytes(data)
    cli(compiler, obj, work)
    assert (work/'unit.d').read_bytes() == b'unit.o: unit.c local/value.h last.h\n'
    object_record('combined-limit', at_limit, work, list(at_limit))
    artifacts = [work/'unit.o', work/'unit.d']
    before = [stamp(path) for path in artifacts]
    over_limit = {**at_limit, last_header: b'\n\n'}
    (work/last_header).write_bytes(over_limit[last_header])
    error = cli(compiler, obj, work, 1)
    assert not error.stdout and error.stderr == b"cozaic: source 'last.h' exceeds input capacity\n"
    assert [stamp(path) for path in artifacts] == before
    include_line = at_limit[root_name].split(last_include)[0].count(b'\n')+1
    manifest['rejects'].append(dict(name='combined-capacity', files=files_for_worker(over_limit),
        diagnostic=dict(file=root_name, line=include_line, column=1, reason='source capacity exceeded: last.h')))

    block_edges = b' '*32767 + b'\\\r\n\\\n'
    block_edges = block_edges.ljust(98303) + b'\\\r\n\\\n  _Atomic int outside;\n'
    # Invalid bytes after a mapped prefix must reach the scalar validator
    # at every position in a scanned word, before the include is requested.
    prefix = b'#include "missing.h"\n\\\r\n'
    word_edges = []
    for lane in range(8):
        padding = 64 + (lane - len(prefix)) % 8
        bad, reason = ((b'\rX', 'only LF or CRLF source lines are supported') if lane % 2
                       else (b'\0X', 'source must be non-NUL ASCII'))
        word_edges.append((f'word-edge-{lane}', prefix + b' ' * padding + bad + b'\n',
                           root_name, 3, padding + 1, reason))
    for name, value, file, line, col, reason in [
        ('largest', b'\\\n'*65532+b'#error \n', root_name, 65533, 2, 'unsupported preprocessing directive'),
        ('block-edges', block_edges, root_name, 5, 3, 'C keyword outside the implemented grammar'),
        ('physical-first', b'#include "missing.h"\n\\\r\nx\0\n', root_name, 3, 2,
         'source must be non-NUL ASCII'),
        ('dangling', b'#include "missing.h"\n\\\n', root_name, 2, 1,
         'line splicing requires a continued line'),
        ('mapped-header', b'#include "local/value.h"\n', header, 2, 3,
         'expected function macro parameter name'),
    ] + word_edges:
        provided = {root_name: value}
        if file == header:
            provided[header] = b'#define F(x, \\\r\n  7) x\r\n'
        for path, data in provided.items():
            (work/path).write_bytes(data)
        error = cli(compiler, obj, work, 1)
        assert not error.stdout
        assert error.stderr == f'{file}:{line}:{col}: error: {reason}\n'.encode(), (name, error.stderr)
        assert [stamp(path) for path in artifacts] == before
        manifest['rejects'].append(dict(name=name, files=files_for_worker(provided),
                                       diagnostic=dict(file=file, line=line, column=col, reason=reason)))

(results/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print(f'PASS {count} LF/CRLF byte boundaries, mixed GCC links, physical capacity and diagnostics')
