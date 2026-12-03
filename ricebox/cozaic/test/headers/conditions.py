#!/usr/bin/env python3
"""GCC/Make parity for real feature gates, typed comparisons, and #elif."""
import argparse
import os
from pathlib import Path
import random
import re
import shlex
import shutil
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
a = p.parse_args()
cozaic = str(a.compiler.resolve())
root = a.reference_root.resolve()
gcc = str(root/'usr/bin/gcc')
make = str(root/'usr/bin/make')
linker = os.getenv('CC_ORACLE', 'cc')
env = {**os.environ, 'LC_ALL': 'C'}
for k in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
          'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(k, None)
no_path = {**env, 'PATH': ''}


def run(cmd, cwd=None, *, source=None, status=0, settings=env):
    r = subprocess.run(cmd, cwd=cwd, input=source, env=settings, timeout=15, capture_output=True)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


target = run([gcc, '-dumpmachine']).stdout.decode().strip()
ver = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert ver == '16.2.0', ver
assert run([make, '--version']).stdout.splitlines()[0] == b'GNU Make 4.4.1'
gcc = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{ver}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors']
here = Path(__file__).resolve().parent
fixture = here/'fixture'
pp = ['-E', '-P', '-x', 'c', '-']


def compare(source, expect, flags=()):
    for compiler, settings in (([cozaic], no_path), (gcc, env)):
        actual = run([*compiler, *flags, *pp], source=source, settings=settings).stdout.split()
        assert actual == expect, (compiler[0], flags, source, actual, expect)


def condition(source_file, directives, contained):
    lines = [line for line in source_file.read_bytes().splitlines()
             if re.match(rb'^#[ \t]*(?:'+directives+rb')[ \t]+', line) and contained in line]
    assert len(lines) == 1, (source_file, contained, lines)
    return lines[0]

cut = bytes((92,10))
def continued(source_file, directives, contained):
    first = condition(source_file, directives, contained)
    assert first.endswith(cut[:1]), first
    source = source_file.read_bytes()
    assert source.count(first+b'\n') == 1
    at = source.index(first+b'\n')
    end = at+len(first)
    while source[end-1:end] == cut[:1]:
        end = source.index(b'\n', end+1)
    return source[at:end]


# Feed the actual branch header text, not retyped examples. The marker
# bodies intentionally do not stand in for whole Wayland/libc compiles.
ricebox = here.parents[2]
wayland = ricebox/'everyday/test/wayland/server.c'
first = condition(wayland, b'if', b'EVERYDAY_TEST_QUICKSHELL')
probe = first+b'\nyes\n#else\nno\n#endif\n'
for flags, want in (([], b'no'), (['-DEVERYDAY_TEST_QUICKSHELL'], b'yes'),
                    (['-DEVERYDAY_TEST_ALPHA_FIXTURE=0'], b'yes')):
    compare(probe, [want], flags)

musl = root/'usr/include/features.h'
first = condition(musl, b'if', b'__STDC_VERSION__ >= 199901L || defined(__cplusplus)')
probe = first+b'\nkeyword\n#elif !defined(__GNUC__)\nblank\n#else\nalias\n#endif\n'
reset = ['-U__STDC_VERSION__', '-U__GNUC__']
for flags, want in (([], b'blank'), (['-D__STDC_VERSION__=199901'], b'keyword'),
                    (['-D__STDC_VERSION__=199900', '-D__GNUC__=16'], b'alias'),
                    (['-D__cplusplus=202002'], b'keyword')):
    compare(probe, [want], [*reset, *flags])

zdict = root/'usr/include/zdict.h'
second = condition(zdict, b'elif', b'(__GNUC__ >= 4) && !defined(__MINGW32__)')
probe = b'#ifdef ZDICTLIB_VISIBILITY\noverride\n'+second+b'\nvisibility\n#else\nplain\n#endif\n'
for flags, want in ((['-D__GNUC__=16'],b'visibility'),
                    (['-D__GNUC__=3'],b'plain'),
                    (['-D__GNUC__=16','-D__MINGW32__'],b'plain'),
                    (['-DZDICTLIB_VISIBILITY='],b'override')):
    compare(probe, [want], ['-U__GNUC__', *flags])

# The pinned zlib conditions intentionally distinguish an absent or
# empty macro from an explicit zero, without a numeric replacement
# string pass. Copy only the relevant directives, not the whole header.
zconf = root/'usr/include/zconf.h'
z_reset = condition(zconf, b'if', b'-_LARGEFILE64_SOURCE - -1')
z_check = condition(zconf, b'if', b'_LFS64_LARGEFILE-0')
z_want = condition(zconf, b'if', b'_FILE_OFFSET_BITS-0')
probe = (z_reset+b'\n#undef _LARGEFILE64_SOURCE\n#endif\n'+
         z_check+b'\n#define Z_LFS64\n#endif\n'+z_want+b'\n#define Z_WANT64\n#endif\n'+
         b'#ifdef _LARGEFILE64_SOURCE\nkeep\n#endif\n#ifdef Z_LFS64\nlfs\n#endif\n'
         b'#ifdef Z_WANT64\nwant64\n#endif\n')
for definitions, want in (
    ([], []),
    (['_LARGEFILE64_SOURCE=', '_LFS64_LARGEFILE=', '_FILE_OFFSET_BITS=64'], [b'keep']),
    (['_LARGEFILE64_SOURCE=0', '_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS=64'], [b'lfs', b'want64']),
    (['_LARGEFILE64_SOURCE=1', '_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS=32'], [b'keep', b'lfs']),
    (['_LFS64_LARGEFILE=1', '_FILE_OFFSET_BITS='], [b'lfs']),
):
    compare(probe, want, ['-D'+x for x in definitions])

curses = root/'usr/include/curses.h'
wide = condition(curses, b'if', b'_XOPEN_SOURCE - 0 >= 500')
deprecated = condition(curses, b'if', b'__GNUC_MINOR__ - 0 >= 2')
probe = wide+b'\nwide\n#endif\n'+deprecated+b'\ndeprecated\n#endif\n'
for major, minor, xopen, want in (
    (3, 1, 499, []), (3, 2, 499, [b'deprecated']),
    (2, 9, 500, [b'wide']), (4, 0, 500, [b'wide', b'deprecated']),
):
    compare(probe, want, ['-U__GNUC__', '-U__GNUC_MINOR__', f'-D__GNUC__={major}',
                         f'-D__GNUC_MINOR__={minor}', f'-D_XOPEN_SOURCE={xopen}'])

headers = root/'usr/include'
math_test = condition(headers/'math.h', b'if', b'100*__GNUC__+__GNUC_MINOR__')
bio_test = condition(headers/'openssl/bio.h', b'if', b'__GNUC__ * 10 + __GNUC_MINOR__')
api_test = condition(headers/'openssl/macros.h', b'if', b'OPENSSL_VERSION_MAJOR * 10000')
probe = (math_test+b'\nmath_gate\n#endif\n'+bio_test+b'\nbio_gate\n#endif\n'+
         api_test+b'\napi_gate\n#endif\n')
for major, minor, api, want in (
    (3, 2, 30499, []), (3, 3, 30500, [b'math_gate']),
    (4, 3, 30501, [b'math_gate', b'api_gate']), (4, 4, 30500, [b'math_gate', b'bio_gate']),
):
    compare(probe, want, ['-U__GNUC__', '-U__GNUC_MINOR__', f'-D__GNUC__={major}',
                         f'-D__GNUC_MINOR__={minor}', f'-DOPENSSL_API_LEVEL={api}',
                         '-DOPENSSL_VERSION_MAJOR=3', '-DOPENSSL_VERSION_MINOR=5'])

ssl_alignment = condition(headers/'openssl/ssl3.h', b'if', b'& (SSL3_ALIGN_PAYLOAD - 1)')
probe = ssl_alignment+b'\ninvalid\n#else\nunchanged\n#endif\n'
for value, want in (('0', b'unchanged'), ('1', b'unchanged'), ('3', b'invalid'),
                    ('8', b'unchanged'), ('12', b'invalid'), ('16u', b'unchanged'),
                    ('255u', b'invalid'), ('256u', b'unchanged')):
    compare(probe, [want], ['-DSSL3_ALIGN_PAYLOAD='+value])

# Use the exact comment-bearing conditions from the pinned corpus.
lp64_gate = condition(curses, b'if', b'/* cf_cv_enable_lp64 */')
builtin_bool = condition(curses, b'elif', b'/* USE_BUILTIN_BOOL */')
term_gate = condition(headers/'term.h', b'if', b'/* #if HAVE_TERMIOS_H && HAVE_TCGETATTR */')
menu_gate = condition(headers/'menu.h', b'if', b'/* not yet: !NCURSES_OPAQUE_MENU')
probe = (lp64_gate+b'\nlp64\n#endif\n#if 0\nwrong\n'+builtin_bool+b'\nbool_gate\n#endif\n'
         +term_gate+b'\nterm_gate\n#endif\n'+menu_gate+b'\nmenu_gate\n#endif\n')
for flag, want in (([], [b'bool_gate',b'term_gate',b'menu_gate']),
                   (['-D_LP64=1'], [b'lp64',b'bool_gate',b'term_gate',b'menu_gate']),
                   (['-D__cplusplus=201103'], [b'term_gate',b'menu_gate'])):
    compare(probe, want, ['-U_LP64','-U__cplusplus',*flag])

locale_test = continued(headers/'locale.h',b'if',b'defined(_POSIX_SOURCE) || defined(_POSIX_C_SOURCE)')
default_test = continued(musl,b'if',b'!defined(_POSIX_SOURCE) && !defined(_POSIX_C_SOURCE)')
probe = locale_test+b'\nlocale_gate\n#endif\n'+default_test+b'\ndefault_gate\n#endif\n'
for flags, want in (([], [b'default_gate']), (['-D_XOPEN_SOURCE=700'], [b'locale_gate']),
                    (['-D__STRICT_ANSI__=1'], [])):
    compare(probe, want, ['-U__STRICT_ANSI__',*flags])
event_test = continued(headers/'event2/visibility.h',b'elif',b'from extra import')
probe = b'#if 0\nwrong\n'+event_test+b'\nevent_gate\n#endif\n'
compare(probe, [], [])
compare(probe, [b'event_gate'], ['-DEVENT_VISIBILITY_WANT_DLLIMPORT'])
compare(probe, [b'event_gate'], ['-Devent_extra_shared_EXPORTS'])
lzma_test = continued(headers/'lzma.h',b'elif',b'defined(__GNUC__) && (__GNUC__ > 3')
probe = b'#if 0\nwrong\n'+lzma_test+b'\nlzma_gate\n#endif\n'
for minor, want in ((2, []),(3,[b'lzma_gate'])):
    compare(probe, want, ['-U__GNUC__','-U__GNUC_MINOR__','-D__GNUC__=3',f'-D__GNUC_MINOR__={minor}'])

# Test the actual byte-order alternatives, including Linux AIO's reversed
# branch order, and the strict/GNU split from both pinned GCC headers.
for relative, left, right, second_kind in (
    ('linux/acct.h','BIG','LITTLE',b'elif'), ('linux/aio_abi.h','LITTLE','BIG',b'elif'),
    ('linux/raid/md_p.h','BIG','LITTLE',b'elif'), ('sound/asound.h','BIG','LITTLE',b'if'),
):
    first, second = (condition(headers/relative, kind, f'? __BYTE_ORDER == __{end}_ENDIAN'.encode())
                     for kind, end in ((b'if', left), (second_kind, right)))
    independent = second_kind == b'if'
    probe = first+b'\n'+left.encode()+b'\n'+(b'#endif\n' if independent else b'')
    probe += second+b'\n'+right.encode()+b'\n'+(b'' if independent else b'#else\nother\n')+b'#endif\n'
    both = ['__BIG_ENDIAN=4321','__LITTLE_ENDIAN=1234']
    neither = [] if independent else [b'other']
    legacy = [b'BIG',b'LITTLE'] if independent else [left.encode()]
    for defines, want in (
        ([], neither), (['__BIG_ENDIAN'], [b'BIG']), (['__LITTLE_ENDIAN'], [b'LITTLE']),
        (both, legacy), (['__BYTE_ORDER=4321', *both], [b'BIG']),
        (['__BYTE_ORDER=1234', *both], [b'LITTLE']), (['__BYTE_ORDER=42', *both], neither),
    ):
        compare(probe, want, ['-U__BYTE_ORDER','-U__BIG_ENDIAN','-U__LITTLE_ENDIAN',
                                *['-D'+d for d in defines]])
for subdir in ('include','install-tools/include'):
    limit = root/f'usr/lib/gcc/{target}/{ver}/{subdir}/limits.h'
    first = condition(limit, b'if', b'? defined (__USE_GNU)')
    probe = first+b'\nexternal\n#else\nstrict\n#endif\n'
    for defines, want in (
        ([], b'external'), (['__STRICT_ANSI__'], b'strict'),
        (['__GNU_LIBRARY__'], b'strict'), (['__GNU_LIBRARY__','__USE_GNU'], b'external'),
    ):
        compare(probe, [want], ['-U__STRICT_ANSI__','-U__GNU_LIBRARY__','-U__USE_GNU',
                                *['-D'+d for d in defines]])

# The musl contract explicitly branches on target plain-char signedness.
# Preserve the real predicate and change one byte to distinguish its twin.
char_gate = condition(headers/'limits.h', b'if', rb"'\xff' > 0")
assert char_gate.count(rb'\xff') == 1
probe = char_gate+b'\nunsigned_byte\n#else\nsigned_byte\n#endif\n'
compare(probe, [b'signed_byte'])
twin = probe.replace(rb'\xff', rb'\x7f')
assert len(twin) == len(probe) and sum(a!=b for a,b in zip(twin,probe))==1
compare(twin, [b'unsigned_byte'])
assert run([*gcc, '-funsigned-char', *pp], source=probe).stdout.split() == [b'unsigned_byte']
run([cozaic, '-funsigned-char', *pp], source=probe, status=2, settings=no_path)

# Pin the reference ABI independently of the compiler hosting this test.
predefines = set(run([*gcc, '-dM', '-E', '-x', 'c', '-'], source=b'').stdout.splitlines())
assert {b'#define __SIZEOF_WCHAR_T__ 4', b'#define __WCHAR_TYPE__ int',
        b'#define __WCHAR_WIDTH__ 32', b'#define __WCHAR_MAX__ 0x7fffffff'} <= predefines
for header in ('stdint.h','wchar.h'):
    wide_gate = condition(headers/header, b'if', rb"L'\0'-1 > 0")
    probe = wide_gate+b'\nunsigned_wide\n#else\nsigned_wide\n#endif\n'
    compare(probe, [b'signed_wide'])
    assert run([*gcc, '-fshort-wchar', *pp], source=probe).stdout.split() == [b'unsigned_wide']
    twin = probe.replace(rb"L'\0'",rb"L'\2'")
    assert len(twin) == len(probe) and sum(a!=b for a,b in zip(twin,probe))==1
    compare(twin, [b'unsigned_wide'])
for flag in ('-fshort-wchar','-fwide-exec-charset=UTF-16LE'):
    run([cozaic, flag, *pp], source=probe, status=2, settings=no_path)

positives = (
    ('1 || 0 && 0', True), ('(1 || 0) && 0', False), ('0 == 1 < 2', False),
    ('0 == 1 == 0', True), ('2 < 1 < 3', True), ('!2 == 0', True),
    ('!!(0||1)', True), ('1 || defined(DONT_LOOK_UP)', True),
    ('0 && defined(DONT_LOOK_UP)', False), ('defined EMPTY', True),
    ('!defined(UNDEFINED) && !UNDEFINED', True), ('EMPTY 1 EMPTY', True),
    ('VALUE >= 4 && VALUE <= 4L', True),
    ('+010 == 8 && 0xFUL == 15 && 017lu == 15', True),
    ('-1 < 1LL', True), ('-1 > 1u', True), ('-1 < 1U', False),
    ('-1 == 18446744073709551615ULL', True), ('-1U > 0', True),
    ('0xffffffffffffffff == -1', True), ('01000000000000000000000 > 0', True),
    ('0x8000000000000000 > 9223372036854775807L', True),
    ('-9223372036854775807ll < 0', True),
    ('8 - 3 - 2 == 3', True), ('8 - (3 - 2) == 3', False),
    ('8 - 3 + 2 == 7', True), ('1 + 2 < 3', False), ('4 == 2 + 2', True),
    ('-1 + 0U > 0', True), ('-1 + 0L > 0', False),
    ('0U - 1 == 18446744073709551615ULL', True),
    ('18446744073709551615ULL + 1 == 0', True),
    ('(-9223372036854775807L - 1) - 1U == 9223372036854775807U', True),
    ('0 && (9223372036854775807L + 1)', False),
    ('1 || (-9223372036854775807L - 2)', True),
    ('1 || -(-9223372036854775807L - 1)', True),
    ('2 + 3 * 4 == 14', True), ('(2 + 3) * 4 == 14', False),
    ('18 / 3 / 2 == 3', True), ('18 / (3 / 2) == 3', False),
    ('17 % 5 * 2 == 4', True), ('-5 % 2 == -1', True),
    ('-5 % -2 == -1 && 5 % -2 == 1', True), ('-5 / 2 == -2', True),
    ('(-9223372036854775807L - 1) / 1U == 9223372036854775808U', True),
    ('18446744073709551615U * 2U == 18446744073709551614U', True),
    ('1 || 1 / 0', True), ('0 && (1 % 0)', False),
    ('1 || (9223372036854775807L * 2)', True),
    ('1 || ((-9223372036854775807L - 1) % -1)', True),
    ('3*2/2 == 3 // trailing line comment', True),
    ('2 & 0 == 0', False), ('(2 & 0) == 0', True),
    ('1 | 2 ^ 3', True), ('(1 | 2) ^ 3', False),
    ('2 ^ 1 & 0', True), ('(2 ^ 1) & 0', False),
    ('0 && 0 | 1', False), ('(0 && 0) | 1', True),
    ('(~1L == -2 && ~1U > 0) || 0', True),
    ('~~5L == 5 && ~~5U == 5U', True),
    ('(-1 | 0U) > 0 && !((-1 | 0L) > 0)', True),
    ('1 || (0 & (1/0))', True), ('0 && (1 | (1/0))', False),
    ('/* leading */1 /* trailing */', True),
    ('1/**//***/&&/**/1/**/ // trailing line comment', True),
    ('(8/**//2)==4 && 3 /* star * then slash / */ * 2 == 6', True),
    ('defined/**/(/**/EMPTY/**/) && defined/**/EMPTY', True),
    ('EMPTY/**/1/**/EMPTY/**/', True),
    ('1 || (/**/1/0/* unevaluated, but lexically valid */)', True),
    ('('*64+'1'+')'*64, True),
    ('1 || 0 ? 0 : 1', False), ('1 || (0 ? 0 : 1)', True),
    ('1 ? 0 : 1 ? 1 : 1', False), ('(1 ? 0 : 1) ? 1 : 1', True),
    ('1 ? 0 ? 1 : 0 : 1', False), ('0 ? 1 : 1 ? 1 : 0', True),
    ('-1 < (1U ? 0L : 1L)', True), ('(0 ? 1U : -1L) < 0', False),
    ('1 ? defined(EMPTY) : (1 / 0)', True),
    ('0 ? (-9223372036854775807L - 2) : 1', True),
    ('0 && (1 ? (1 / 0) : (5 % 0))', False),
    ('1 || (1 ? 0 : (1U / 0))', True),
    ('0 ? 0 : '*64+'1', True),
    (r"'\x80' == -128 && '\377' == -1 && '\000' == 0", True),
    (r"(1 ? -1 : ('\xff' / 0)) < 0", True),
    (r"1 || ('\xff' / 0)", True),
    (r"'?'?('\t' == 9):'\x80'", True),
    (r"'(' == 40 && ')' == 41 && ':' == 58 && '/' == 47", True),
    (r"L'\xff' == 255 && '\xff' == -1 && L'\777' == 511", True),
    (r"L'\x80000000' == -2147483648LL && L'\xffffffff' == -1", True),
    (r"(1 ? -1 : (L'\x80000000' / 0)) < 0", True),
    (r"1 || (L'\x80000000' / 0)", True),
)
data = b''.join(f'#if {expr}\nyes\n#else\nno\n#endif\n'.encode() for expr, _ in positives)
compare(data, [b'yes' if yes else b'no' for _, yes in positives],
        ['-DEMPTY=', '-DVALUE=4'])
compare(b'#if 0\n#if unsupported()\nwrong\n#endif\n#elif 1\none\n'
        b'#elif 1 / 0\nwrong\n#elif undefined_macro()\nwrong\n#else\nwrong\n#endif\n',
        [b'one'])
compare(b'#if 1\nfirst\n#elif 123 /* a skipped condition\n#endif\n*/\n'
        b'#elif 0\nwrong\n#endif\nafter\n', [b'first', b'after'])
compare(b'#define FN(x) x\n#if !FN/**/ && 1\nbare\n#endif\n', [b'bare'])

# Exact boundary: turning one otherwise inert byte into '/' closes
# a long comment early. Neither a length check nor deleting bytes
# and retokenizing their neighbours can choose the same outcome.
comment = b'*'*64000
long_test = b'#if 1 /*'+comment+b'*/ && 1\nlong_gate\n#endif\n'
compare(long_test, [b'long_gate'])
mid = len(long_test)//2
changed = long_test[:mid]+b'/'+long_test[mid+1:]
assert len(changed) == len(long_test) and long_test[mid-1:mid+1] == b'**'
for bad in (
    changed,
    b'#if 1/**/2\nwrong\n#endif\n',
    b'#if 0 |/**/| 1\nwrong\n#endif\n',
    b'#if defined(EM/**/PTY)\nwrong\n#endif\n',
    b'#if 1 /**/ (\nwrong\n#endif\n',
):
    native = run([cozaic, *pp], source=bad, status=1, settings=no_path)
    assert not native.stdout
    run([*gcc, *pp], source=bad, status=1)

multiline = b'#if 1 /* open\nclose */ && 0\nwrong\n#else\nother\n#endif\n'
assert run([*gcc, *pp], source=multiline).stdout.split() == [b'other']
native = run([cozaic, *pp], source=multiline, status=1, settings=no_path)
assert not native.stdout and b'1:7: error: block comment must close' in native.stderr

spaced_cuts = (
    (b'#if 1 && '+cut+b'1\nleft\n#endif\n', [b'left']),
    (b'#if 1 &&'+cut+b' 1\nright\n#endif\n', [b'right']),
    (b'#if defined '+cut+b'(EMPTY) &&'+cut+b' 1\ndefined_gate\n#endif\n', [b'defined_gate']),
    (b'#if 1 || '+cut+cut+b' (1/0)\nconsecutive\n#endif\n', [b'consecutive']),
    (b'#if 1 /* comment '+cut+b' closes */ && 1\nclosed\n#endif\n', [b'closed']),
    (b'#if 1 // hides the apparent endif '+cut+b'#endif\nlive\n#endif\n', [b'live']),
    (b'#if 1\nwinner\n#elif 1 // skipped logical line '+cut+b'#endif\nwrong\n'
     b'#else\nwrong\n#endif\nafter\n', [b'winner',b'after']),
    (b'#if 0\n#if 1 /* masked opener '+cut+b' closes */\nwrong\n#endif\n#endif\n'
     b'after\n', [b'after']),
)
for data, want in spaced_cuts:
    for ending in (b'\n',b'\r\n'):
        compare(data.replace(b'\n',ending), want, ['-DEMPTY='])
compare(b'#if 1'+(b' && '+cut+b' 1')*200+b'\nmany\n#endif\n', [b'many'])

compare(b'#if 1 &'+cut+b'& 1\nmerged\n#endif\n', [b'merged'])
for merged in (b'1'+cut+b'2', b'1 /'+cut+b'* omitted */'):
    src = b'#if '+merged+b'\nmerged\n#endif\n'
    assert run([*gcc,*pp], source=src).stdout.split() == [b'merged']
    bad = run([cozaic,*pp], source=src, status=1, settings=no_path)
    assert not bad.stdout and b'retained whitespace' in bad.stderr
compare(b'#if 1 ? /* selected */ 1 : '+cut+b' (1 / 0)\nchoice\n#endif\n', [b'choice'])
compare(rb"#if L 'a' == 97"+b'\nchar_token\n#endif\n', [b'char_token'], ['-DL='])
compare(rb"#if L'a' == 97"+b'\nprefixed_token\n#endif\n', [b'prefixed_token'], ['-DL=0'])
compare(b'#if '+cut+b" '\\x7f' > 0\nchar_after_cut\n#endif\n", [b'char_after_cut'])
compare(b'#if '+cut+b" L'\\0' == 0\nwide_after_cut\n#endif\n", [b'wide_after_cut'])
long_head = b"#if '\\x"
long_hex = long_head+b'0'*32768+b"80' == -128\nlong_hex\n#endif\n"
compare(long_hex, [b'long_hex'])
long_twin = long_head+b'1'+long_hex[len(long_head)+1:]
bad = run([cozaic, *pp], source=long_twin, status=1, settings=no_path)
assert not bad.stdout and b'character escape exceeds one byte' in bad.stderr
run([*gcc, *pp], source=long_twin, status=1)
wide_head = b"#if L'\\x"
wide_long = wide_head+b'0'*16384+b"80000000' == -2147483648LL\nlong_wide_hex\n#endif\n"
compare(wide_long, [b'long_wide_hex'])
wide_twin = wide_head+b'1'+wide_long[len(wide_head)+1:]
bad = run([cozaic, *pp], source=wide_twin, status=1, settings=no_path)
assert not bad.stdout and b'wide character escape exceeds 32 bits' in bad.stderr
run([*gcc, *pp], source=wide_twin, status=1)
for spaced in (b"'"+cut+b" '", b"' "+cut+b"'", b"L'"+cut+b" '"):
    data = b'#if '+spaced+b' == 32\nchar_inside_cut\n#endif\n'
    assert run([*gcc, *pp], source=data).stdout.split() == [b'char_inside_cut']
    bad = run([cozaic, *pp], source=data, status=1, settings=no_path)
    assert not bad.stdout and b'splicing inside conditional character constants' in bad.stderr

# Independent integer arithmetic determines both expected value and
# overflow on a Cartesian matrix around sign, word and limb boundaries.
high = 1 << 63
mask = 2*high-1
limb = 1 << 32
words = [(x, False) for x in (-high, 1-high, -limb, -1, 0, 1, limb//2,
                               limb-1, limb, limb+2, high-2, high-1)]
words += [(x, True) for x in (0, 1, high-1, high, mask)]
def c_word(x, uns):
    return (f'(-{high-1}L - 1)' if not uns and x == -high else
            f'({x}{"U" if uns else "L"})')

def word_check(expr, result, uns):
    # Check both the word and the tag: a high word differs at < 0.
    # A low word differs at < -1 due to the unsigned conversion.
    bound = 0 if result & high else -1
    check = int(result < (bound & mask if uns else bound))
    return (f'#if (({expr}) == {c_word(result,uns)}) && (({expr}) < ({bound})) == {check}\n'
            'pass\n#else\nwrong\n#endif\n')

matrix = []
rejected = []
for aa, au in words:
    for bb, bu in words:
        for op in ('+', '-', '*', '/', '%'):
            expr = f'{c_word(aa,au)} {op} {c_word(bb,bu)}'
            uns = au or bu
            x, y = (aa & mask, bb & mask) if uns else (aa, bb)
            if op == '+':
                result = x+y
            elif op == '-':
                result = x-y
            elif op == '*':
                result = x*y
            else:
                if not y:
                    rejected.append((expr, b'division by zero', True))
                    continue
                q = abs(x)//abs(y)
                if (x < 0) != (y < 0):
                    q = -q
                if not uns and not -high <= q < high:
                    # GCC 16.2 accepts INTMAX_MIN % -1 as 0, outside
                    # C11's representable-quotient domain (§6.5.5).
                    rejected.append((expr, b'integer overflow', op == '/'))
                    continue
                result = q if op == '/' else x-q*y
            if uns:
                result &= mask
            elif not -high <= result < high:
                rejected.append((expr, b'integer overflow', True))
                continue
            matrix.append(word_check(expr,result,uns))

bitwise = []
for aa, au in words:
    a_word = c_word(aa,au)
    bitwise.append(word_check(f'~{a_word}', mask-aa if au else -1-aa, au))
    for bb, bu in words:
        uns = au or bu
        x, y = (aa & mask, bb & mask) if uns else (aa, bb)
        for op, r in (('&', x & y), ('^', x ^ y), ('|', x | y)):
            bitwise.append(word_check(f'{a_word} {op} {c_word(bb,bu)}', r, uns))

# Distinguish every bit of either result domain, including bit 63.
for i in range(64):
    b = 1 << i
    for x, uns in ((b, True), (b if b < high else -high, False)):
        tok = c_word(x,uns)
        for expr in (f'{tok} & -1L', f'0L | {tok}', f'{tok} ^ 0L'):
            bitwise.append(word_check(expr,x,uns))
        bitwise.append(word_check(f'~{tok}', mask-x if uns else -1-x, uns))

selection = []
for yes, yu in words:
    for no, nu in words:
        uns = yu or nu
        for selector, selected in ((0, no), (1, yes)):
            selection.append(word_check(f'{selector} ? {c_word(yes,yu)} : {c_word(no,nu)}',
                                        selected & mask if uns else selected, uns))

# The dead operand determines type, not value. Both type-preserving
# and type-erasing syntax must work without evaluating the zero divides.
for dead, uns in (
    ('1U / 0', True), ('1U % 0', True), ('-(1U / 0)', True), ('+(1U / 0)', True),
    ('1 + 1U / 0', True), ('1U - 1 / 0', True), ('1U * (1 / 0)', True),
    ('1U & (1 / 0)', True), ('1 ^ (1U / 0)', True), ('1U | (1 / 0)', True),
    ('~(1U / 0)', True), ('!(1U / 0)', False),
    ('1U / 0 || 1', False), ('1 && (1U / 0)', False), ('1 < (1U / 0)', False),
    ('1U == 1 / 0', False), ('defined(EMPTY)', False),
    ('(1 / 0) ? (2 / 0) : (3U / 0)', True),
    ('(1 / 0) ? (2U / 0) : (3 / 0)', True),
    ('(1U / 0) ? (2 / 0) : (3 / 0)', False),
):
    selected = mask if uns else -1
    selection += [word_check(f'1 ? -1 : ({dead})', selected, uns),
                  word_check(f'0 ? ({dead}) : -1', selected, uns)]

characters = []
wide_characters = []
for b in range(256):
    wanted = b if b < 128 else b-256
    spellings = [f"'\\x{b:02X}'", f"'\\{b:03o}'"]
    if 0x20 <= b <= 0x7e and chr(b) not in "'\\":
        spellings.append(f"'{chr(b)}'")
    characters += [word_check(s, wanted, False) for s in spellings]
    wide_characters += [word_check('L'+s, b, False) for s in spellings]
for letter,b in (('a',7),('b',8),('f',12),('n',10),('r',13),('t',9),('v',11),
                 ("'",39),('"',34),('?',63),('\\',92)):
    characters.append(word_check(f"'\\{letter}'", b, False))
    wide_characters.append(word_check(f"L'\\{letter}'", b, False))
wide_characters += [word_check(f"L'\\{n:03o}'", n, False) for n in range(256,512)]
wide_rng = random.Random(22531981)
wide_words = [1 << k for k in range(32)]
wide_words += [511, 65535, 65536, 0x7ffffffe, 0x7fffffff, 0x80000001, 0xfffffffe, 0xffffffff]
wide_words += [wide_rng.getrandbits(32) for _ in range(192)]
for n in wide_words:
    signed = n if n < (1 << 31) else n-(1 << 32)
    wide_characters.append(word_check(f"L'\\x{n:X}'", signed, False))

for cases in (matrix, bitwise, selection, characters, wide_characters):
    for i in range(0,len(cases),96): # stay inside the existing source cap
        part = cases[i:i+96]
        compare(''.join(part).encode(), [b'pass']*len(part))
rejected += [(expr, b'division by zero', True) for expr in ('0 & (1/0)', '1 | (1/0)', '0 ^ (1/0)')]
rejected.append(('-~9223372036854775807L', b'integer overflow', True))
rejected += [('0 ? 1 : (7 / 0)', b'division by zero', True),
             ('1 ? (7 / 0) : 1', b'division by zero', True),
             ('1 ? 9223372036854775807L + 1 : 0', b'integer overflow', True)]
for expr, reason, gcc_rejects in rejected:
    data = f'#if {expr}\nyes\n#endif\n'.encode()
    native = run([cozaic, *pp], source=data, status=1, settings=no_path)
    assert not native.stdout and reason in native.stderr
    if gcc_rejects:
        assert reason in run([*gcc, *pp], source=data, status=1).stderr
    else:
        assert not run([*gcc, *pp], source=data).stdout.strip()

for expr, reason in (
    ('1 ? 2 3', b"expected ':' in conditional expression"),
    ('0 ? (1 +) : 2', b'expected conditional operand'),
    ('1 ? 1 : (2 +)', b'expected conditional operand'),
    ('1 ? /* omitted */ : 2', b'expected conditional operand'),
    ('1 ? 1 :> 2', b'unsupported conditional expression token'),
    ('1 ? 1, 2 : 3', b'unsupported conditional expression token'),
    ('1 || (1 ? 1 : (1 +))', b'expected conditional operand'),
):
    data = f'#if {expr}\nwrong\n#endif\n'.encode()
    bad = run([cozaic,*pp], source=data, status=1, settings=no_path)
    assert not bad.stdout and reason in bad.stderr, (expr, bad.stderr)
    run([*gcc,*pp], source=data, status=1) # GCC may have streamed output before diagnosing.

for literal, reason, gcc_status in (
    ("''", b'empty conditional character constant', 1),
    ("'x", b'unterminated conditional character constant', 1),
    (r"'\x'", b'character escape requires a digit', 1),
    (r"'\x100'", b'character escape exceeds one byte', 1),
    (r"'\400'", b'character escape exceeds one byte', 1),
    (r"'\8'", b'unsupported conditional character escape', 1),
    (r"'\e'", b'unsupported conditional character escape', 1),
    (r"'\u00e9'", b'unsupported conditional character escape', 0),
    ("'ab'", b'character constant must contain one byte', 0),
    (r"'\1234'", b'character constant must contain one byte', 0),
    (r"u'\0'", b'prefixed character constants', 0),
    (r"U'\0'", b'prefixed character constants', 0),
    (r"L'\x'", b'character escape requires a digit', 1),
    (r"L'\x100000000'", b'wide character escape exceeds 32 bits', 1),
    (r"L'\e'", b'unsupported conditional character escape', 1),
    (r"L'\u00e9'", b'unsupported conditional character escape', 0),
    ("L'ab'", b'wide character constant must contain one code unit', 0),
):
    test = literal if literal == "'x" else f'1 || ({literal})'
    data = f'#if {test}\nkept\n#endif\n'.encode()
    bad = run([cozaic,*pp], source=data, status=1, settings=no_path)
    assert not bad.stdout and reason in bad.stderr, (literal, bad.stderr)
    run([*gcc,*pp], source=data, status=gcc_status)

# The two skip flags may occupy both bits at the maximum group level.
deep = b'#if 1\n'*64 + b'last\n#elif 1 / 0\nwrong\n#else\nwrong\n'
deep += b'#endif\n' + b'#elif 0\nwrong\n#endif\n'*63
compare(deep, [b'last'])

rng = random.Random(349831)
atoms = ('0', '1', '-1', '010', '5L', '0x9999999999999999',
         '18446744073709551615ULL', 'VALUE', 'UNDEFINED', 'defined EMPTY')
operators = ('&&', '||', '==', '!=', '<', '<=', '>', '>=', '+', '-', '*', '&', '^', '|')

def expression(depth):
    if not depth or rng.randrange(3) == 0:
        return rng.choice(atoms)
    lhs = expression(depth-1)
    if rng.randrange(4) == 0:
        return '!('+lhs+')'
    rhs = expression(depth-1)
    text = f'{lhs} {rng.choice(operators)} {rhs}'
    return '('+text+')' if rng.randrange(2) else text

def group(depth):
    data = []
    for i in range(rng.randrange(1, 4)):
        data.append(('#elif ' if i else '#if ')+expression(2)+'\n')
        data.append(f'word_{rng.randrange(100000)}\n')
        if depth and rng.randrange(3) == 0:
            data.append(group(depth-1))
    if rng.randrange(2):
        data.append(f'#else\nalternative_{rng.randrange(100000)}\n')
    data.append('#endif\n')
    return ''.join(data)

for _ in range(8):
    tree = ''.join(group(4) for _ in range(16)).encode()
    flags = ['-DVALUE=4', '-DEMPTY=']
    expected = run([*gcc, *flags, *pp], source=tree).stdout.split()
    compare(tree, expected, flags)

for _ in range(3):
    probes = []
    for i in range(32):
        x,y,a,b,c = (f'({expression(2)})' for _ in range(5))
        expr = f'{x} ? {a} : {y} ? {b} : {c}' if i&1 else f'{x} ? {y} ? {a} : {b} : {c}'
        probes.append(f'#if {expr}\nyes\n#else\nno\n#endif\n')
    tree = ''.join(probes).encode()
    flags = ['-DVALUE=4', '-DEMPTY=']
    compare(tree, run([*gcc, *flags, *pp], source=tree).stdout.split(), flags)

gap_rng = random.Random(167202)
parts = ('defined','(','EMPTY',')','&&','(', '3','+', '5','==','8',')', '||','0')
for _ in range(4):
    text = []
    for i in range(48):
        gaps = [gap_rng.choice((' ', '/**/', '/**//***/', ' /* a*b / */\t')) for _ in parts]
        text.append('#if '+''.join(a+g for a,g in zip(parts,gaps))+'\ncomment_case\n#endif\n')
    compare(''.join(text).encode(), [b'comment_case']*48, ['-DEMPTY='])

epoch = 1700000000
makefile = '''app: conditions.o additive.o multiplicative.o bitwise.o comments.o continued.o selection.o character.o wide_character.o driver.o
	$(LINKER) -o $@ $^
conditions.o: conditions.c
	$(COMPILE) -c $< -MMD
additive.o: additive.c
	$(COMPILE) -c $< -MMD
multiplicative.o: multiplicative.c
	$(COMPILE) -c $< -MMD
bitwise.o: bitwise.c
	$(COMPILE) -c $< -MMD
comments.o: comments.c
	$(COMPILE) -c $< -MMD
continued.o: continued.c
	$(COMPILE) -c $< -MMD
selection.o: selection.c
	$(COMPILE) -c $< -MMD
character.o: character.c
	$(COMPILE) -c $< -MMD
wide_character.o: wide_character.c
	$(COMPILE) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include conditions.d additive.d multiplicative.d bitwise.d comments.d continued.d selection.d character.d wide_character.d
'''
fixture_headers = {'conditions':'mode', 'additive':'additive',
                   'multiplicative':'multiplicative', 'bitwise':'bitwise',
                   'comments':'comments', 'continued':'continued', 'selection':'selection',
                   'character':'character', 'wide_character':'wide_character'}
updates = (
    ('conditions', '#define MODE 3\n', 3),
    ('additive', '#define FILE_BITS 32\n', 32),
    ('multiplicative', '#define VERSION_MAJOR 3\n#define VERSION_MINOR 2\n', 302),
    ('bitwise', '#define PAYLOAD_ALIGNMENT 12\n', 0),
    ('comments', '#undef COMMENT_CONTROL\n', 0),
    ('continued', '#define CONTINUED_MODE 2\n', 0),
    ('selection', '#define SELECTION_ORDER 42\n', 0),
    ('character', (fixture/'local/character.h').read_text().replace(r'\xff',r'\x7f'), 0),
    ('wide_character', (fixture/'local/wide_character.h').read_text().replace(r"L'\0'",r"L'\2'"), 0),
)
with tempfile.TemporaryDirectory(prefix='cozaic-condition-') as tmp:
    for name, compiler in (('cozaic', [cozaic]), ('gcc', gcc)):
        work = Path(tmp)/name
        (work/'local').mkdir(parents=True)
        (work/'Makefile').write_text(makefile)
        (work/'driver.c').write_text(r'''#include <stdio.h>
int selected(void), already_selected(void), additive_value(void), additive_order(void);
int multiplicative_version(void), multiplicative_division(void), bitwise_alignment(void), bitwise_order(void);
int comment_value(void), comment_spacing(void);
int continued_value(void), continued_order(void);
int selection_value(void), selection_order(void);
int character_value(void), character_order(void);
int wide_character_value(void), wide_character_order(void);
int main(void) {
    printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n", selected(), already_selected(), additive_value(),
           additive_order(), multiplicative_version(), multiplicative_division(),
           bitwise_alignment(), bitwise_order(), comment_value(), comment_spacing(),
           continued_value(), continued_order(), selection_value(), selection_order(),
           character_value(), character_order(), wide_character_value(), wide_character_order());
}
''')
        units = {stem+'.c' for stem in fixture_headers} | {'driver.c'}
        inputs = [file for stem, header in fixture_headers.items() for file in (stem+'.c', f'local/{header}.h')]
        for file in inputs:
            shutil.copyfile(fixture/file, work/file)
        for file in (*inputs, 'driver.c'):
            os.utime(work/file, (epoch, epoch))
        cmd = [make, '-rR', '--no-print-directory', 'app',
               'COMPILE='+shlex.join(compiler), 'LINKER='+linker]
        run(cmd, work)
        deps = {stem+'.d':f'{stem}.o: {stem}.c local/{header}.h\n'
                for stem, header in fixture_headers.items()}
        assert {f:(work/f).read_text() for f in deps} == deps
        expected = [4,7,64,7,303,7,8,7,1,7,3,7,4,7,128,7,32,7]
        assert list(map(int, run(['./app'], work).stdout.split())) == expected
        run([*cmd, '-q'], work)
        outputs = [stem+'.o' for stem in (*fixture_headers, 'driver')] + ['app']
        for i, (stem, header_text, new_value) in enumerate(updates):
            for file in outputs:
                os.utime(work/file, (epoch+2*i+1, epoch+2*i+1))
            header = work/'local'/(fixture_headers[stem]+'.h')
            header.write_text(header_text)
            os.utime(header, (epoch+2*i+2, epoch+2*i+2))
            run([*cmd, '-q'], work, status=1)
            recipes = units & set(run([*cmd, '-n'], work).stdout.decode().split())
            assert recipes == {stem+'.c'}, recipes
            times = {f:(work/f).stat().st_mtime_ns for f in outputs}
            run(cmd, work)
            assert {f for f in outputs if (work/f).stat().st_mtime_ns!=times[f]} == {stem+'.o','app'}
            run([*cmd, '-q'], work)
            assert {f:(work/f).read_text() for f in deps} == deps
            expected[2*i] = new_value
            assert list(map(int, run(['./app'], work).stdout.split())) == expected

    w = Path(tmp)/'cozaic'
    saved = [(w/n).read_bytes() for n in ('conditions.o', 'conditions.d')]
    errors = (
        (b'#if 0\n#if 0\n#else\n#elif 0\n#endif\n#endif\n', b'4:1: error: #elif after #else'),
        (b'#elif 1\n', b'1:1: error: #elif has no matching conditional'),
        (b'#if 0\n#elif\n#endif\n', b'2:6: error: expected conditional operand'),
        (b'#if 1 || (\n#endif\n', b'expected conditional operand'),
        (b'#if 1 || defined(M + 1)\n#endif\n', b"expected ')' after defined operand"),
        (b'#define E\n#if 0 && E\n#endif\n', b'expected conditional operand'),
        (b'#if 1 || 08\n#endif\n', b'invalid conditional integer token'),
        (b'#if 0x10000000000000000U\n#endif\n', b'conditional integer exceeds uintmax_t'),
        (b'#if 9223372036854775808\n#endif\n', b'decimal conditional integer exceeds intmax_t'),
        (b'#if --1\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 1++2\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 0 && (1 +)\n#endif\n', b'expected conditional operand'),
        (b'#if 9223372036854775807L + 1\n#endif\n', b'1:26: error: signed integer overflow'),
        (b'#if -9223372036854775807L - 2\n#endif\n', b'1:27: error: signed integer overflow'),
        (b'#if -(-9223372036854775807L - 1)\n#endif\n', b'1:5: error: signed integer overflow'),
        (b'int preceding;\n#if 7 / 0\n#endif\n', b'2:7: error: division by zero'),
        (b'#if 7 % 0U\n#endif\n', b'1:7: error: division by zero'),
        (b'#if 9223372036854775807L * 2\n#endif\n', b'1:26: error: signed integer overflow'),
        (b'#if (-9223372036854775807L - 1) % -1\n#endif\n', b'signed integer overflow'),
        (b'#if 1 || (2 *)\n#endif\n', b'expected conditional operand'),
        (b'#if 1 %= 2\n#endif\n', b'unsupported conditional expression token'),
        (b'#if 1 &= 2\n#endif\n', b'1:7: error: unsupported conditional expression token'),
        (b'#if 1 ^= 2\n#endif\n', b'1:7: error: unsupported conditional expression token'),
        (b'#if 1 |= 2\n#endif\n', b'1:7: error: unsupported conditional expression token'),
        (b'#if 1 || (1 &)\n#endif\n', b'1:14: error: expected conditional operand'),
        (b'#if 0 & (1 / 0)\n#endif\n', b'1:12: error: division by zero'),
        (b'#if -~9223372036854775807L\n#endif\n', b'1:5: error: signed integer overflow'),
        (b'#if 1 /*/\n#endif\n', b'1:7: error: block comment must close'),
        (b'#if 1 || /* across lines\n*/ 1\n#endif\n', b'1:10: error: block comment must close'),
        (b'#if 1/**/2\n#endif\n', b'1:10: error: unexpected conditional expression token'),
        (b'#define FN(x) x\n#if FN/**/(1)\n#endif\n',
         b'2:5: error: function macro calls in preprocessing conditions are unsupported'),
        (b'#if defined(EM/**/PTY)\n#endif\n', b"expected ')' after defined operand"),
        (b'#if (1 + '+cut+b' 2 * '+cut+b'  )\n#endif\n', b'3:3: error: expected conditional operand'),
        (b'#if 1'+cut+b'2\n#endif\n', b'1:6: error: conditional line splicing requires'),
        (b'#if 1 '+cut, b'1:7: error: conditional line splicing requires'),
        (b'#if 1 '+cut[:1]+b' \n && 1\n#endif\n', b'1:7: error: line splicing with trailing whitespace'),
        (b'#i'+cut+b'f 1\n#endif\n', b'1:3: error: line splicing is supported only'),
        (b'#define F '+cut+b' 1\nint x;\n', b'1:11: error: line splicing is supported only'),
        (b'#include "missing.h"\n/*\n#if 1 '+cut+b' && 1\n*/\n',
         b'3:7: error: line splicing is supported only'),
        (b'#if 1 <<= 2\n#endif\n', b'unsupported conditional expression token'),
        (b'#if '+b'('*65+b'1'+b')'*65+b'\n#endif\n', b'conditional expression nesting exceeds 64'),
        (b'#if 1 ? 2 3\n#endif\n', b"1:11: error: expected ':' in conditional expression"),
        (b'#if 1 ? 1 : '+cut+b' (2 +)\n#endif\n', b'2:6: error: expected conditional operand'),
        (b'#if 0 ? 1 : 7 / 0\n#endif\n', b'1:15: error: division by zero'),
        (b'#if '+b'0 ? 0 : '*65+b'1\n#endif\n', b'conditional expression nesting exceeds 64'),
        (b"#if 1 || "+cut+b" ('\\x100' / 0)\n#endif\n", b'2:3: error: conditional character escape exceeds one byte'),
        (b"#if u'\\0'-1 > 0\n#endif\n", b'1:5: error: u/U-prefixed character constants'),
        (b"#if 1 || "+cut+b" (L'\\x100000000' / 0)\n#endif\n",
         b'2:3: error: conditional wide character escape exceeds 32 bits'),
        (b"#if L'"+cut+b" ' == 32\n#endif\n", b'1:5: error: splicing inside conditional character constants'),
        (b"#if '"+cut+b" ' == 32\n#endif\n", b'1:5: error: splicing inside conditional character constants'),
        (b'#define defined 1\n', b'defined cannot be a macro name'),
    )
    for data, message in errors:
        (w/'conditions.c').write_bytes(data)
        result = run([cozaic, '-c', 'conditions.c', '-MMD'], w, status=1, settings=no_path)
        assert message in result.stderr, (data, message, result.stderr)
        assert [(w/n).read_bytes() for n in ('conditions.o', 'conditions.d')] == saved
    assert not list(w.rglob('.cozaic-*.tmp'))

print(f'PASS: real Wayland/musl/Zstd/zlib/curses/OpenSSL conditions, {len(matrix)} arithmetic, '
      f'{len(bitwise)} bitwise, {len(selection)} choice, {len(characters)} byte and '
      f'{len(wide_characters)} wide character results, '
      f'plus {len(rejected)} arithmetic rejects '
      '(one intentional C11/GCC UB difference), '
      'pinned ncurses comments + 192 seeded cases and the 64k one-byte twin; '
      'pinned musl/libevent/liblzma continuations, LF/CRLF, '
      'pinned Linux/ALSA/GCC choice predicates; GCC 16.2.0 + Make 4.4.1 isolated '
      '4→3, 64→32, 303→302, 8→0, 1→0, 3→0, choice 4→0, byte 128→0 and wide 32→0 rebuilds; '
      'musl limits/stdint/wchar predicates and 32/16 KiB leading-zero character escapes; '
      'lazy #elif and retained artifacts')
