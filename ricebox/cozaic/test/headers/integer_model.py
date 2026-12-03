#!/usr/bin/env python3
"""Target LP64 integer contracts with pinned GCC and Worker replay."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for flag in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+flag, type=Path, required=True)
args = parser.parse_args()
co, old, root, out = map(Path.resolve, (args.compiler, args.baseline, args.reference_root, args.results))
out.mkdir(parents=True, exist_ok=True)
env = dict(os.environ, LC_ALL='C')
for key in ('CPATH', 'C_INCLUDE_PATH', 'CPLUS_INCLUDE_PATH', 'LIBRARY_PATH',
            'COMPILER_PATH', 'GCC_EXEC_PREFIX', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
gcc = root/'usr/bin/gcc'
triplet = 'x86_64-alpine-linux-musl'
ref = [gcc, '--sysroot='+str(root), f'-B{root}/usr/libexec/gcc/{triplet}/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
manifest = {'objects': [], 'preprocessed': [], 'rejects': []}


def run(command, cwd=out, status=0):
    settings = dict(env, PATH='') if command[0] in (co, old) else env
    result = subprocess.run(command, cwd=cwd, env=settings, capture_output=True, timeout=30)
    assert result.returncode == status, (command, result.returncode, result.stdout[-1000:], result.stderr)
    if status:
        assert not result.stdout
    return result


assert run([gcc, '-dumpmachine']).stdout == triplet.encode()+b'\n'
assert run([gcc, '-dumpfullversion']).stdout == b'16.2.0\n'


def files_at(name, files):
    cwd = out/name
    for path, data in files.items():
        dest = cwd/path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    return cwd


def sources(files):
    return [[name, data.decode('ascii')] for name, data in files.items()]


def record(name, cwd, files, *, object_file='unit.o', root_file='unit.c', deps=None, **options):
    artifact = name+'.o'
    (out/artifact).write_bytes((cwd/object_file).read_bytes())
    manifest['objects'].append(dict(name=name, root=root_file, object=artifact,
        dependencies=deps or list(files), files=sources(files), **options))


def snapshot(path):
    st = path.stat()
    return path.read_bytes(), st.st_ino, st.st_mtime_ns


def reject(name, cwd, files, message, file, line, col, options=(), **worker_options):
    for path, content in files.items():
        (cwd/path).write_bytes(content)
    keep = [snapshot(cwd/path) for path in ('unit.o', 'unit.d')]
    rejected = run([co, *options, '-c', '-MMD', 'unit.c'], cwd, 1)
    assert rejected.stderr == f'{file}:{line}:{col}: error: {message}\n'.encode(), (name, rejected.stderr)
    assert [snapshot(cwd/path) for path in ('unit.o', 'unit.d')] == keep
    manifest['rejects'].append(dict(name=name, files=sources(files),
        diagnostic=dict(file=file, line=line, column=col, reason=message), **worker_options))


mask64 = 2**64-1
literals = [
    (r"'ab'", 0x6162, 1), (r"'\u00e9'", 0xc3a9, 1),
    (r"'abcde'", 0x62636465, 1), (r"L'ab'", 98, 1),
    (r"L'\U0001f600'", 0x1f600, 1), (r"u'\uffff'", 65535, 1),
    (r"U'\xffffffff'", 2**32-1, 0),
    ('2147483647', 2**31-1, 1), ('2147483648', 2**31, 1), ('4294967296', 2**32, 1),
    ('9223372036854775807', 2**63-1, 1), ('9223372036854775807LL', 2**63-1, 1),
    ('0x80000000', 2**31, 0), ('0x80000000L', 2**31, 1), ('0x100000000', 2**32, 1),
    ('0x7fffffffffffffff', 2**63-1, 1), ('0x8000000000000000L', 2**63, 0),
    ('0xffffffffffffffff', mask64, 0), ('0xffffffffffffffffLL', mask64, 0),
    ('0Xf123456789aBcDeFLLU', 0xf123456789abcdef, 0),
    ('037777777777', 2**32-1, 0), ('040000000000', 2**32, 1),
    ('0777777777777777777777', 2**63-1, 1), ('01000000000000000000000', 2**63, 0),
    ('01777777777777777777777uLL', mask64, 0), ('18446744073709551615U', mask64, 0),
    ('18446744073709551615uL', mask64, 0), ('18446744073709551615llU', mask64, 0),
    ('4294967295u', 2**32-1, 0), ('4294967296u', 2**32, 0),
    ('0x0000000000000000000000000000000076543210fEdCbA98', 0x76543210fedcba98, 1),
]
unit, driver = [], []
for i, (word, value, signed) in enumerate(literals):
    unit += [f'unsigned long long value{i}(void){{return {word};}}',
             f'int signed{i}(void){{return ({word}-{word}-1)<0;}}']
    driver += [f'unsigned long long value{i}(void); int signed{i}(void);']
driver += ['int main(void){']
for i, (_, value, signed) in enumerate(literals):
    driver += [f'if(value{i}()!=0x{value:x}ULL||signed{i}()!={signed})return {i+1};']
driver += ['return 0;}']
def encode(lines):
    return ('\n'.join(lines)+'\n').encode('ascii')

files = {'unit.c':encode(unit)}
work = files_at('literals', {**files, 'driver.c':encode(driver)})
run([co, '-c', '-MMD', 'unit.c'], work)
run([*ref, '-c', 'unit.c', '-o', 'gcc.o'], work)
run([*ref, '-static', '-no-pie', 'driver.c', 'unit.o', '-o', 'mixed'], work)
run([*ref, '-static', '-no-pie', 'driver.c', 'gcc.o', '-o', 'oracle'], work)
run(['./mixed'], work)
run(['./oracle'], work)
record('integer-literals', work, files)
assert (work/'unit.d').read_bytes() == b'unit.o: unit.c\n'

for name, word, reason in [
    ('decimal-signed-overflow', '9223372036854775808L', 'decimal integer literal exceeds signed long long'),
    ('decimal-overflow', '18446744073709551616UL', 'integer literal exceeds 64 bits'),
    ('octal-overflow', '02000000000000000000000ULL', 'integer literal exceeds 64 bits'),
    ('hex-overflow', '0x10000000000000000U', 'integer literal exceeds 64 bits'),
    ('invalid-octal', '0109', 'invalid digit in octal integer literal'),
    ('no-hex-digit', '0xU', 'expected hex digits'),
    ('mixed-long-suffix', '1uLl', 'invalid integer literal spelling or suffix'),
    ('repeated-unsigned-suffix', '1uLu', 'invalid integer literal spelling or suffix'),
    ('pp-number-boundary', '0xE+1', 'invalid integer literal spelling or suffix'),
]:
    data = f'#define BAD {word}\r\nunsigned long long test(void){{return BAD;}}\r\n'.encode()
    reject(name, work, {'unit.c':data}, reason, 'unit.c', 2, 38)

legacy = {'unit.c':b'#include "legacy.h"\nunsigned long long mix(int x){return x+VALUE;}\n',
          'legacy.h':b'#define VALUE 0xfedcba9876543210ULL\n'}
legacy_dir = files_at('unchanged', legacy)
run([old, '-c', '-MMD', 'unit.c'], legacy_dir)
kept = [(legacy_dir/path).read_bytes() for path in ('unit.o', 'unit.d')]
run([co, '-c', '-MMD', 'unit.c'], legacy_dir)
assert kept == [(legacy_dir/path).read_bytes() for path in ('unit.o', 'unit.d')]
record('unchanged-full-literal', legacy_dir, legacy)

profile = 'x86_64-linux-musl'
cc_profile = ['--target='+profile, '--sysroot=sys']
worker_profile = dict(targetProfile=profile, sysroot='sys')
pins = {
    'stdint.h':'b6e77f1611e56cf499233172cab8bc09c0f7d937f3daa5ad552e1712fc6663e5',
    'bits/alltypes.h':'a8990c268ef62ec2e6963e757a0efad856ed4fd3611f6c28e7df17962697cc4c',
    'bits/stdint.h':'da756261a2d5fcd7b64bcc323d91897c75a1f9b3883cf2dbf6d066454ae6f511',
    'limits.h':'d6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12',
    'features.h':'6d228e77b88b69f70f9157548b6ec673ffc6b998ce6035fbbee0caddb8442903',
    'stdbool.h':'5cd1f701b5e927e4e39bcc69f4b7e437a98c8821168e69171c626502a6fc13d9',
}
headers = {}
for name, digest in pins.items():
    raw = (root/'usr/include'/name).read_bytes()
    assert hashlib.sha256(raw).hexdigest() == digest, name
    headers['sys/usr/include/'+name] = raw

contract = b'''#ifndef CONTRACT
#define CONTRACT
#include <stdint.h>
#include <limits.h>
#include <stdbool.h>
extern int8_t tiny;
extern short signed bias;
extern const uint64_t ceiling;
extern bool ready;
extern unsigned long tentative;
uint64_t transfer(int8_t, uint8_t, bool, short, uint8_t, char, uint16_t, int8_t,
                  long int unsigned, short int signed, long long, unsigned long long);
signed char clip(unsigned long long);
unsigned short identity(unsigned short);
_Bool truth(unsigned long long);
int8_t noisy_signed(void);
uint16_t noisy_half(void);
bool noisy_bool(void);
long long bias_read(void);
#endif
'''
defs = b'''#include "contract.h"
int8_t tiny = -120;
short signed bias = -25000;
const uint64_t ceiling = UINT64_C(0xf123456789abcdef);
bool ready = UINT64_C(0x100000000);
unsigned long tentative;
static const short hidden = -1234;
long long bias_read(void) { return hidden + bias; }
uint64_t transfer(int8_t a, uint8_t b, bool c, short d, uint8_t e, char f, uint16_t g,
                  int8_t h, long int unsigned i, short int signed j, long long k,
                  unsigned long long l) {
    return (uint64_t)(a + b + c + d + e + f + g + h + j + k) + i + l;
}
signed char clip(unsigned long long x){return x;}
unsigned short identity(unsigned short x){return x;}
_Bool truth(unsigned long long x){return x;}
'''
caller = b'''#include "contract.h"
int main(void) {
    if (tiny != -120 || bias != -25000 || bias_read() != -26234 ||
        ceiling != UINT64_C(0xf123456789abcdef) || !ready || tentative != 0) return 1;
    tiny += 127; bias -= 10UL; tentative += UINT64_C(0x100000005);
    if (tiny != 7 || bias != -25010 || tentative != UINT64_C(0x100000005)) return 2;
    int8_t a = -19; uint8_t b = 253; bool c = true; short d = -230; uint8_t e = 199;
    char f = -57; uint16_t g = 65500; int8_t h = -99; short j = -1900;
    if (transfer(a,b,c,d,e,f,g,h,UINT64_C(0x100000000),j,-1000,UINT64_C(0x300000000))
        != UINT64_C(0x400000000) + 62648) return 3;
    if ((long)clip(254) != -2 || (unsigned)identity(0x1234) != 4660 ||
        !truth(UINT64_C(0x100000000)) || truth(0)) return 4;
    if ((long long)noisy_signed() != -2 || (unsigned long)noisy_half() != 65534 ||
        !noisy_bool()) return 5;
    uint16_t high = 65535; char plain = -1; unsigned char u = 255;
    if (high+1 != 65536 || (high>>15) != 1 || CHAR_MIN != -128 ||
        (plain>>31) != -1 || ~u != -256 || (int)(high ? plain : u) != -1) return 6;
    const unsigned short frozen = high;
    if (frozen!=65535 || u++!=255 || u!=0 || ++u!=1) return 7;
    bool indicator = (uint64_t)1 << 50;
    if (--indicator || !++indicator || (indicator = UINT64_C(0x8000000000000000)) != true)
        return 8;
    int dst = -5;
    if ((dst += UINT64_C(0x100000005)) != 0 || dst != 0) return 9;
    signed char small = -3;
    if ((small += 258UL) != -1 || (small *= 129L) != 127 ||
        (small >>= 4) != 7 || (small -= 264UL) != -1) return 10;
    unsigned long long q = UINT64_C(0x1100000000);
    q -= UINT64_C(0x1000000000); q += 12; q <<= 2; q >>= 2; q /= 3; q %= 13;
    if (q != UINT64_C(0x10000000c)/3%13) return 11;
    if (-1<UINT32_MAX || !(-1L<UINT32_MAX) || -1LL<ULONG_MAX) return 12;
    int8_t bytes[3]; unsigned short halves[2]; long long words[2];
    bytes[0]=-1; bytes[1]=4; bytes[2]=-7; halves[0]=65534; halves[1]=2;
    words[0]=UINT64_C(0x1200000000); words[1]=-4;
    if (bytes[0] + bytes[1] + bytes[2] != -4 || ++halves[1]!=3 ||
        words[0]+words[1] != UINT64_C(0x11fffffffc)) return 13;
    return 0;
}
'''
# The psABI leaves the bits outside the returned type unspecified.
noisy = b'''.text
.globl noisy_signed
noisy_signed:
    movabs $0xfedcba98765432fe, %rax
    ret
.globl noisy_half
noisy_half:
    movabs $0xfedcba987654fffe, %rax
    ret
.globl noisy_bool
noisy_bool:
    movabs $0xfedcba9876543201, %rax
    ret
.section .note.GNU-stack,"",@progbits
'''
typed = {'defs.c':defs, 'caller.c':caller, 'contract.h':contract, **headers}
scalar_dir = files_at('scalar-abi', {**typed, 'noisy.s':noisy})
run([*ref, '-c', 'noisy.s', '-o', 'noisy.o'], scalar_dir)
for source in ('defs.c', 'caller.c'):
    stem = source[:-2]
    run([co, *cc_profile, '-c', '-MD', source], scalar_dir)
    run([*ref, '-nostdinc', '-isystem', 'sys/usr/include', '-c', source, '-o', stem+'-gcc.o'], scalar_dir)
    # Both sources resolve precisely the same header identities.
    deps = [source, 'contract.h', *headers]
    assert (scalar_dir/(stem+'.d')).read_bytes().split() == [(stem+'.o:').encode(), *map(str.encode, deps)]
    record('scalar-'+stem, scalar_dir, typed, object_file=stem+'.o',
           root_file=source, deps=deps, **worker_profile)
for callee, caller_object in [('defs.o','caller-gcc.o'), ('defs-gcc.o','caller.o'),
                              ('defs.o','caller.o'), ('defs-gcc.o','caller-gcc.o')]:
    run([*ref, '-static', '-no-pie', callee, caller_object, 'noisy.o', '-o', 'scalar-check'], scalar_dir)
    run(['./scalar-check'], scalar_dir)

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print('PASS scalar storage and mixed GCC calls across six registers and stack slots')
print(f'PASS {len(literals)} LP64 literal values and signedness against GCC 16.2, '
      f'{len(manifest["rejects"])} retained-output diagnostics, and unchanged ELF/dependencies')
