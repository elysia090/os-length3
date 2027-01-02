#!/usr/bin/env python3
"""Exercise native large capacity, old profile limits, and atomic outputs."""
from argparse import ArgumentParser
from pathlib import Path
import subprocess
import tempfile

CAP = 4 * 1024 * 1024
TARGET = '--target=x86_64-linux-musl'

parser = ArgumentParser(description=__doc__)
for lane in ('compact', 'wide', 'large'):
    parser.add_argument(f'--{lane}', type=Path, required=True)
args = parser.parse_args()
compact, wide, large = (getattr(args, lane).resolve(strict=True) for lane in ('compact', 'wide', 'large'))


def run(directory, *command, status=0):
    result = subprocess.run(list(map(str, command)), cwd=directory, capture_output=True, timeout=30)
    assert result.returncode == status, (result.args, result.returncode, result.stderr)
    return result


def build(directory, compiler, leaf='unit.c', *, target=True, status=0):
    return run(directory, compiler, *([TARGET, '-I.'] if target else []), '-c', leaf,
               '-MD', '-o', 'unit.o', status=status)


with tempfile.TemporaryDirectory(prefix='cozaic-large-profile-') as temp:
    d = Path(temp)
    src, obj, dep = (d / f'unit.{suffix}' for suffix in ('c', 'o', 'd'))

    def output():
        return obj.read_bytes(), dep.read_bytes()

    def refuse(compiler, diagnostic, *, target=True, leaf='unit.c'):
        retained = output()
        err = build(d, compiler, leaf, target=target, status=1).stderr
        assert err == diagnostic, err
        assert output() == retained, ('rejection replaced output', compiler, err)

    # High (all nonzero) payload bits and 23-bit source sites must not
    # collide with the token kind. No debug info embeds the position.
    witness = b'unsigned long long value(void){return 0xFEDCBA9876543210ULL;}\n'
    src.write_bytes(witness)
    build(d, compact)
    reference = output()
    for compiler in (wide, large):
        build(d, compiler)
        assert output() == reference

    # At exactly 4 MiB, the terminator and T_END index are in bounds.
    src.write_bytes(witness.rjust(CAP, b' '))
    build(d, large)
    assert output() == reference
    refuse(wide, b'unit.c:1:1: error: expanded source exceeds 384 KiB\n')
    src.write_bytes(witness.rjust(128 * 1024 + 1, b' '))
    refuse(compact, b'unit.c:1:131073: error: expanded source exceeds 128 KiB\n')
    refuse(large, b"cozaic: source 'unit.c' exceeds input capacity\n", target=False)
    src.write_bytes(b'int value(void){return 1;\n'.rjust(CAP, b' '))
    refuse(large, b'unit.c:2:1: error: unclosed function body\n')
    src.write_bytes(witness.rjust(CAP + 1, b' '))
    refuse(large, f'unit.c:1:{CAP + 1}: error: expanded source exceeds 4 MiB\n'.encode())

    # Macro output has more than 32 Ki mapping rows and 128 Ki tokens.
    # The final compilation uses names after those rows and disambiguates
    # a bad late token from a truncated line/column.
    src.write_bytes(b'#define NOOP ;\nstatic void pad(void){\n' +
                    b'NOOP\n' * 140_000 + b'}\n#include "late.h"\n')
    late = d / 'late.h'
    late.write_bytes(b'unsigned long long value(void){pad();return 0xFEDCBA9876543210ULL;}\n'
                     .rjust((1 << 21) + 512, b' '))
    build(d, large)
    assert dep.read_text() == 'unit.o: unit.c late.h\n'
    (d / 'driver.c').write_text(
        'unsigned long long value(void);\nint main(void){return value()!=0xFEDCBA9876543210ULL;}\n')
    run(d, 'cc', 'driver.c', 'unit.o', '-o', 'witness')
    run(d, './witness')
    late_bad = late.read_bytes().replace(b'0xFEDCBA9876543210ULL', b'unknown             ')
    late.write_bytes(late_bad)
    column = late_bad.index(b'unknown') + 1
    refuse(large, f'late.h:1:{column}: error: unknown variable\n'.encode())

    # Record #384 occupies the highest type identity. Its bit 11 can
    # no longer be borrowed for the register qualifier.
    records = b''.join(f'struct R{i}{{int x;}};\n'.encode() for i in range(384))
    src.write_bytes(records + b'int sum(register struct R383 s, const struct R383 *p){return s.x+p->x;}\n')
    build(d, large)
    (d / 'driver.c').write_text('struct R383{int x;};\n'
                              'int sum(struct R383, const struct R383 *);\n'
                              'int main(void){struct R383 s={17};return sum(s,&s)!=34;}\n')
    run(d, 'cc', 'driver.c', 'unit.o', '-o', 'witness')
    run(d, './witness')
    src.write_bytes(records + b'int sum(register struct R383 s){return (&s)->x;}\n')
    refuse(large, b'unit.c:385:41: error: cannot take the address of a register object\n')
    src.write_bytes(records + b'  struct R384{int x;};\n')
    refuse(large, b'unit.c:385:3: error: too many record types\n')

    # A real emitted text section beyond both old output budgets. Use
    # repeated volatile accesses so the staging buffer cannot elide it.
    code = b'int amount(void){volatile unsigned v=0;\n'
    end = b'return (int)v;}\n'
    src.write_bytes(code + b'v+=1;\n' * 150_000 + end)
    build(d, large)
    assert 512 * 1024 < obj.stat().st_size <= CAP
    (d / 'driver.c').write_text('int amount(void); int main(void){return amount()!=150000;}\n')
    run(d, 'cc', 'driver.c', 'unit.o', '-o', 'witness')
    run(d, './witness')
    # Code just within the staging buffer still exceeds the ELF buffer once
    # framed, and more code exceeds the staging buffer itself. Neither may
    # replace the files. Each division takes more bytes than its source.
    code = b'int amount(void){volatile unsigned v=0;\n'
    src.write_bytes(code + b'v/=7u;\n' * 1000 + end)
    build(d, large)
    small = obj.stat().st_size
    src.write_bytes(code + b'v/=7u;\n' * 2000 + end)
    build(d, large)
    size = (obj.stat().st_size - small) // 1000
    for repeats in (CAP // size - 8, CAP // size + 1000):
        src.write_bytes(code + b'v/=7u;\n' * repeats + end)
        refuse(large, b'unit.c:1:1: error: module exceeds output capacity\n')

print('PASS hosted large source, mappings, tokens, type IDs, output, and rejection rollback')
