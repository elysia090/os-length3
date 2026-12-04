#!/usr/bin/env python3
"""Target LP64 integer contracts with pinned GCC and Worker replay."""
import argparse
import hashlib
import json
import os
import random
import re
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


def elf_object_symbols(cwd, obj, expected):
    inspect = root/'usr/bin/readelf'
    text = run([inspect, '-SW', obj], cwd).stdout.decode()
    sections = dict(re.findall(r'\[\s*(\d+)\]\s+(\.\S+)', text))
    text = run([inspect, '-sW', obj], cwd).stdout.decode()
    symbols = {fields[7]:fields for line in text.splitlines()
               if len(fields := line.split()) == 8 and fields[3] == 'OBJECT'}
    for name, (width, section, binding) in expected.items():
        fields = symbols[name]
        assert int(fields[1], 16)%width == 0 and int(fields[2]) == width, fields
        assert sections[fields[6]] == section and fields[4] == binding, fields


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
elf_object_symbols(scalar_dir, 'defs.o', {
    'tiny':(1,'.data','GLOBAL'), 'bias':(2,'.data','GLOBAL'), 'ceiling':(8,'.rodata','GLOBAL'),
    'ready':(1,'.data','GLOBAL'), 'tentative':(8,'.data','GLOBAL'), 'hidden':(2,'.rodata','LOCAL'),
})
for callee, caller_object in [('defs.o','caller-gcc.o'), ('defs-gcc.o','caller.o'),
                              ('defs.o','caller.o'), ('defs-gcc.o','caller-gcc.o')]:
    run([*ref, '-static', '-no-pie', callee, caller_object, 'noisy.o', '-o', 'scalar-check'], scalar_dir)
    run(['./scalar-check'], scalar_dir)

ice_header = b'''#ifndef INTEGER_TEST
#define INTEGER_TEST
#include "contract.h"
enum signed_model {
    NEGATIVE = -1,
    RIGHT = (128 >> 2 >> 1),
    WIDTH = (sizeof(uint16_t) << 2) + 1,
    SAFE = 1 ? ~(~0u << WIDTH) : 1/0
};
typedef enum unsigned_model {
    ZERO, CAPACITY = (sizeof(uint8_t[2][5]) + 11) / 3,
    INDIRECT = sizeof(void *)
} unsigned_model;
enum signed_model signed_echo(enum signed_model);
unsigned_model unsigned_echo(unsigned_model);
long long constants(void);
#endif
'''
ice_source = br'''#include "integer.h"
extern int unevaluated(int);
_Static_assert(sizeof(char)==1 && _Alignof(short)==2 && _Alignof(long long)==8, "LP64 widths");
_Static_assert(sizeof(_Bool)==1 && sizeof(+(_Bool)1)==4, "boolean promotion");
_Static_assert(sizeof(+u'\uffff')==4 && sizeof(u'\uffff')==2 && sizeof(U'\U0001f600')==4, "character types");
_Static_assert(sizeof(2147483647)==4 && sizeof(2147483648)==8 && sizeof(040000000000)==8, "literal types");
_Static_assert(sizeof(unevaluated(1))==4 && sizeof(int[3][2])==24 && _Alignof(int **) == 8 && sizeof(enum unsigned_model *) == 8, "type-only forms");
_Static_assert(INT8_MIN==-128 && UINT16_MAX==65535 && LLONG_MIN<0 && WCHAR_MAX>0, "limits");
_Static_assert(RIGHT==16 && WIDTH==9 && SAFE==511 && CAPACITY==7 && INDIRECT==8, "integer constant expressions");
_Static_assert((1 ? -1L : 0ULL)>0 && (0 && (2 << 99))==0 && (1||1/0), "conversions and non-evaluation");
static const uint64_t mask = (UINT64_C(1) << 44) | (sizeof(uint16_t) + 7),
                      mask_width = sizeof("xy" "\n");
const bool mask_nonzero = (UINT64_C(1) << 35);
int int_min = INT_MIN;
enum signed_model signed_echo(enum signed_model x) { return x; }
unsigned_model unsigned_echo(unsigned_model x) { return x; }
long long constants(void) {
    enum local { FIRST = WIDTH, LAST = FIRST + 3 };
    int data[((((LAST-FIRST)*2)|1))];
    short unsigned counter = CAPACITY;
    _Static_assert(sizeof(data) == 7 * sizeof(int), "array extent");
    _Static_assert(sizeof(++counter)==sizeof(uint16_t), "unevaluated operand");
    data[0]=FIRST; data[1]=LAST;
    {
        enum local { FIRST = -19 };
        enum local value = FIRST;
        if(value>0||FIRST!=-19)return -1;
    }
    if(FIRST!=9||counter!=7||!mask_nonzero||int_min!=INT_MIN||mask_width!=4)return -2;
    return mask + data[0] + data[1] + sizeof(data);
}
'''
ice_client = b'''#include "integer.h"
int main(void) {
    if(signed_echo(NEGATIVE)!=-1 || unsigned_echo((unsigned_model)-1)!=UINT_MAX) return 1;
    if((long long)signed_echo(NEGATIVE) != -1 || (uint64_t)unsigned_echo((unsigned_model)-1)!=UINT_MAX) return 2;
    return constants() != (UINT64_C(1) << 44) + 58;
}
'''
ice_files = {'unit.c':ice_source, 'integer.h':ice_header, 'contract.h':contract, **headers}
ice_dir = files_at('constant-contexts', {**ice_files, 'peer.c':ice_client})
run([co, *cc_profile, '-c', '-MD', 'unit.c'], ice_dir)
run([co, *cc_profile, '-c', '-MD', 'peer.c'], ice_dir)
local_ref = [*ref, '-nostdinc', '-isystem', 'sys/usr/include']
run([*local_ref, '-c', 'unit.c', '-o', 'unit-gcc.o'], ice_dir)
run([*local_ref, '-c', 'peer.c', '-o', 'peer-gcc.o'], ice_dir)
for definition, caller_object in [('unit.o','peer-gcc.o'), ('unit-gcc.o','peer.o'), ('unit-gcc.o','peer-gcc.o')]:
    run([*ref, '-static', '-no-pie', definition, caller_object, '-o', 'ice-check'], ice_dir)
    run(['./ice-check'], ice_dir)
ice_deps = ['unit.c', 'integer.h', 'contract.h', *headers]
assert (ice_dir/'unit.d').read_bytes().split() == [b'unit.o:', *map(str.encode, ice_deps)]
record('integer-constant-contexts', ice_dir, ice_files, deps=ice_deps, **worker_profile)

# A typed arithmetic matrix includes full-width wrapping and shifts.
# The Python value and the independent C17 front end must both agree.
rng = random.Random(40126)
assertions = []
for width, suffix, signed in [(32,'',True),(32,'U',False),(64,'L',True),
                              (64,'UL',False),(64,'LL',True),(64,'ULL',False)]:
    mask = (1<<width)-1
    for _ in range(12):
        a = rng.randint(-32000, 32000) if signed else rng.getrandbits(width)
        b = rng.randint(1, 30000) if signed else rng.randint(1, mask)
        count = rng.randrange(width)
        ca, cb = f'({a}{suffix})', f'({b}{suffix})'
        quotient = (-1 if a<0 else 1)*(abs(a)//b)
        values = [
            (f'{ca}+{cb}', a+b), (f'{ca}-{cb}', a-b), (f'{ca}*{cb}', a*b),
            (f'{ca}/{cb}', quotient), (f'{ca}%{cb}', a-quotient*b),
            (f'{ca}|{cb}', a|b), (f'{ca}&{cb}', a&b), (f'{ca}^{cb}', a^b),
            (f'{ca}>>{count}', a>>count), (f'{ca}<{cb}', int(a<b)),
            (f'1 ? {ca} : {cb}', a),
        ]
        if not signed:
            values.append((f'{ca}<<{count}', a<<count))
        for expr, expected in values:
            if not signed:
                expected &= mask
            assertions.append(f'_Static_assert(({expr}) == ({expected}{suffix}), "constant arithmetic");')
assertions.append('_Static_assert('+63*'('+'1'+63*')'+', "63 levels");')
assertions.append('_Static_assert('+360*'0+'+'1, "flat expression");')
matrix_files = {'unit.c':encode(assertions)}
matrix_dir = files_at('constant-matrix', matrix_files)
run([*ref, '-c', 'unit.c', '-o', 'oracle.o'], matrix_dir)
run([co, '-c', '-MMD', 'unit.c'], matrix_dir)
record('integer-constant-matrix', matrix_dir, matrix_files)

for name, marking, reason in [
    ('signed-constant-overflow', 'enum { BAD = 2147483647 @+ 1 };',
     'signed integer overflow in constant expression'),
    ('wide-division-overflow', 'long long bad = (-9223372036854775807LL-1LL)@/-1LL;',
     'signed integer overflow in constant expression'),
    ('evaluated-division-by-zero', 'enum { BAD = 1 ? 3 @/ 0 : 8 };',
     'division by zero in constant expression'),
    ('constant-shift-count', 'enum { BAD = 0u << @32 };',
     'constant shift count is outside the left operand width'),
    ('wide-enumerator-range', 'enum { BAD = @0x100000000ULL };', 'enumerator value is outside int'),
    ('static-assert-false', '@_Static_assert(0, "failed");', 'static assertion failed'),
    ('nonconstant-enumerator', 'extern int x; enum { BAD = 1 || @x };',
     'expected integer constant expression for enumerator'),
    ('nonconstant-array', 'int f(int n){int values[@n];return 0;}',
     'expected constant array length'),
    ('not-an-ice-call', 'int callee(void); int value = 0 && @callee();',
     'expected scalar integer initializer'),
    ('incomplete-enum-size', 'enum Sample { INVALID=sizeof(enum @Sample) };', 'expected a complete enum type'),
    ('rank-identity', 'long function(long); long long @function(long);', 'conflicting function declaration'),
]:
    mark = marking.index('@')
    bad = (marking.replace('@', '')+'\n').encode()
    reject(name, ice_dir, {'unit.c':bad}, reason, 'unit.c', 1, mark+1, cc_profile, **worker_profile)
chain = b'enum { MASK = '+b' | '.join([b'1']*5000)+b' };\nint value(void){return MASK;}\n'
chain_dir = files_at('constant-chain', {'unit.c':chain})
run([old, '-c', '-MMD', 'unit.c'], chain_dir)
chain_before = (chain_dir/'unit.o').read_bytes()
run([*ref, '-c', 'unit.c', '-o', 'oracle.o'], chain_dir)
run([co, '-c', '-MMD', 'unit.c'], chain_dir)
assert (chain_dir/'unit.o').read_bytes() == chain_before
record('integer-constant-chain', chain_dir, {'unit.c':chain})

word = (Path(__file__).resolve().parents[3]/'toolchain/word.h').read_bytes()
assert hashlib.sha256(word).hexdigest() == 'b797227cd10c09d0ddd567576cd7ce4815e961772c3e6c5f6684e66590bf70c0'
word_files = {
    'unit.c':b'#include "word.h"\n_Static_assert(sizeof(u16)==2 && sizeof(u64)==8,"word widths");\n'
             b'u64 word_mask(u64 x){return lower8(x);}\n',
    'word.h':word,
}
sample = b'AZ09[Zx\xff'
expected = int.from_bytes(sample.lower(), 'little')
test = int.from_bytes(sample, 'little')
word_dir = files_at('word-header', {
    **word_files,
    'peer.c':f'unsigned long word_mask(unsigned long);\n'
             f'int main(void){{return word_mask(0x{test:x}UL)!=0x{expected:x}UL;}}\n'.encode(),
})
run([co, '-c', '-MMD', 'unit.c'], word_dir)
run([*ref, '-c', 'unit.c', '-o', 'oracle.o'], word_dir)
for definition in ('unit.o','oracle.o'):
    run([*ref, '-static', '-no-pie', 'peer.c', definition, '-o', 'word-check'], word_dir)
    run(['./word-check'], word_dir)
assert (word_dir/'unit.d').read_bytes() == b'unit.o: unit.c word.h\n'
record('integer-word-header', word_dir, word_files)

print(f'PASS {len(assertions)} typed constant expressions, enum representations, and mixed GCC objects')

# Check the conversion at each observable boundary. Each type owns a
# translation unit so the independently compiled caller exercises its ABI.
integer_types = [
    ('_Bool', 1, False), ('char', 8, True), ('signed char', 8, True),
    ('unsigned char', 8, False), ('short', 16, True), ('unsigned short', 16, False),
    ('int', 32, True), ('unsigned int', 32, False), ('long', 64, True),
    ('unsigned long', 64, False), ('long long', 64, True), ('unsigned long long', 64, False),
]
edges = {0, 1, (1 << 64) - 1}
for bit in (7, 8, 15, 16, 31, 32, 63):
    edges.update((1 << bit) + delta for delta in (-1, 0, 1))
samples = sorted(edges) + [rng.getrandbits(64) for _ in range(8)]


def target_value(value, type_info):
    name, width, signed = type_info
    if name == '_Bool':
        return int(bool(value))
    bits = value & ((1 << width) - 1)
    if signed and bits >> (width - 1):
        return bits - (1 << width)
    return bits


def hex_value(value):
    return f'0x{value & ((1 << 64) - 1):x}ULL'


conversion_checks = 0
for i, source_type in enumerate(integer_types):
    source = source_type[0]
    definitions, declarations, cases = [], [], []
    for j, dest_type in enumerate(integer_types):
        dest = dest_type[0]
        func = f'convert_{j}'
        declarations.append(f'{dest} {func}({source});')
        definitions.append(f'''
{dest} {func}({source} value) {{
    {dest} initialized = value, assigned;
    {dest} array[2];
    assigned = value;
    array[1] = value;
    if (initialized != assigned || array[1] != ({dest})value) return 0;
    return value;
}}''')
        constant_checks = []
        for bits in samples:
            expected = hex_value(target_value(target_value(bits, source_type), dest_type))
            actual = f'({source}){hex_value(bits)}'
            constant_checks.append(f'_Static_assert((unsigned long long)({dest})({actual})'
                                   f'=={expected}, "integer conversion");')
            cases.append(f'if ((unsigned long long){func}({actual}) != {expected}) return {j+1};')
            conversion_checks += 1
        definitions.extend(constant_checks)
    defs_bytes = encode(definitions)
    caller_bytes = encode([*declarations, 'int main(void){', *cases, 'return 0;}'])
    directory = files_at(f'conversions-{i}', {'unit.c':defs_bytes, 'peer.c':caller_bytes})
    for path in ('unit', 'peer'):
        run([co, '-c', '-MMD', path+'.c'], directory)
        run([*ref, '-c', path+'.c', '-o', path+'-gcc.o'], directory)
    for definition, caller_obj in [('unit.o','peer-gcc.o'), ('unit-gcc.o','peer.o')]:
        run([*ref, '-static', '-no-pie', definition, caller_obj, '-o', 'check'], directory)
        run(['./check'], directory)
    record(f'conversion-defs-{i}', directory, {'unit.c':defs_bytes})
    record(f'conversion-caller-{i}', directory, {'peer.c':caller_bytes},
           root_file='peer.c', object_file='peer.o')
print(f'PASS {conversion_checks} conversions in constant expressions, typed storage and both mixed GCC call directions')

(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print('PASS scalar storage and mixed GCC calls across six registers and stack slots')
print(f'PASS {len(literals)} LP64 literal values and signedness against GCC 16.2, '
      f'{len(manifest["rejects"])} retained-output diagnostics, and unchanged ELF/dependencies')
