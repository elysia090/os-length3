#!/usr/bin/env python3
"""Compare real C11 preprocessing, Make rebuilds, and fail-closed macros."""
import argparse
import hashlib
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
p.add_argument('--reference-root', type=Path)
p.add_argument('--header', type=Path, default=Path('/usr/include/linux/iso_fs.h'))
p.add_argument('--baseline', type=Path, help='compare the numeric FTP equivalent and existing numeric defines with this build')
p.add_argument('--ftp-results', type=Path, help='export the pinned FTP record fixture for Chrome')
p.add_argument('--cpio-results', type=Path, help='export the pinned cpio spelling and mode fixture for Chrome')
a = p.parse_args()
if a.ftp_results and not a.reference_root:
    p.error('--ftp-results requires --reference-root')
if a.cpio_results and not a.reference_root:
    p.error('--cpio-results requires --reference-root')
cozaic = [str(a.compiler.resolve())]
baseline = [str(a.baseline.resolve())] if a.baseline else None
env = {**os.environ, 'LC_ALL': 'C'}
for key in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
            'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
clean = {**env, 'PATH': ''}


def run(cmd, work=None, *, data=None, status=0, settings=env):
    r = subprocess.run(cmd, cwd=work, input=data, capture_output=True, env=settings, timeout=20)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


if a.reference_root:
    root = a.reference_root.resolve()
    gcc = [str(root/'usr/bin/gcc')]
    version = run([*gcc, '-dumpfullversion']).stdout.strip().decode()
    target = run([*gcc, '-dumpmachine']).stdout.strip().decode()
    assert version == '16.2.0', version
    gcc += [f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/']
    make = str(root/'usr/bin/make')
else:
    gcc = [os.environ.get('CC_ORACLE', 'gcc')]
    version = run([*gcc, '-dumpfullversion']).stdout.strip().decode()
    make = shutil.which('make')
gcc += ['-std=c11', '-pedantic-errors']
oracle = os.environ.get('CC_LINKER', 'cc')
flags = ['-E', '-P', '-x', 'c', '-']

# Token spelling, not arbitrary pretty-printing between tokens. The
# test grammar is ASCII C11 and contains no universal character names.
token = re.compile(
    rb'(?:u8|[LuU])?"(?:[^"\\]|\\.)*"|[LuU]?\'(?:[^\'\\]|\\.)*\'|'
    rb'[A-Za-z_][A-Za-z0-9_]*|(?:[0-9]|\.[0-9])(?:[EePp][+-]|[A-Za-z0-9_.])*|'
    rb'%:%:|<<=|>>=|\.\.\.|\+\+|--|->|<<|>>|<=|>=|==|!=|&&|\|\||'
    rb'[+*/%&^|\-]=|##|<:|:>|<%|%>|%:|\S'
)

def same(data, expected=None):
    got = run(cozaic+flags, data=data, settings=clean).stdout
    want = run(gcc+flags, data=data).stdout
    assert token.findall(got) == token.findall(want), (data, got, want)
    if expected is not None:
        assert token.findall(got) == expected, (data, got, expected)


fixture = Path(__file__).resolve().parent/'fixture'
same((fixture/'alias_raw.c').read_bytes(), [b'"A"', b'A_tail', b'L', b"'a'", b"L'a'"])
same(b'#define GROUP (1U << 1)\n#define NAME 2\n#define NAMED (NAME)\n'
     b'#if GROUP == NAMED\nsame_value\n#endif\n', [b'same_value'])
same(b'#define F(x) x\n#define A F\n#if defined(A)\nhas_alias\n#endif\n', [b'has_alias'])
invalid_cli_alias = run(cozaic+['-DA=B']+flags, data=b'A\n', status=1, settings=clean)
assert not invalid_cli_alias.stdout and b'macro value must be a single integer token or empty' in invalid_cli_alias.stderr
same(b'''#define A B
#define A B
#if defined(A) && !defined(B) && !A
present
#endif
A
#define B 17u
#if A == 17u
A
#endif
#undef B
A
#define B
2+A+3
#undef A
A
''', [b'present',b'B',b'17u',b'B',b'2',b'+',b'+',b'3',b'A'])
same(b'''#define SPARE 1
#define A B
#define B C
#define C B
#undef SPARE
#define HEAD A
HEAD A B C
#define SELF SELF
SELF
#if defined(HEAD) && !HEAD && !SELF
zero
#endif
''', [b'B',b'B',b'B',b'C',b'SELF',b'zero'])
long_name = b'A'+b'B'*62
same(b'#define HEAD '+long_name+b'\n#define '+long_name+b' 7\nHEAD\n', [b'7'])
cycle = b''.join(f'#define A{i} A{(i+1)%128}\n'.encode() for i in range(128))
same(cycle+b'A0 A127\n', [b'A0',b'A127'])

alias_rng = random.Random(418401)
keys = [f'A{i}'.encode() for i in range(8)]
for _ in range(24):
    edges = {k:alias_rng.choice([*keys,b'VALUE',b'EMPTY',b'UNKNOWN']) for k in keys}
    values = {b'VALUE':b'37u',b'EMPTY':b''}
    expected = []
    for k in keys:
        seen = set()
        while k in edges and k not in seen:
            seen.add(k)
            k = edges[k]
        end = values.get(k,k)
        if end:
            expected.append(end)
        expected.append(b';')
    source = b'#define VALUE 37u\n#define EMPTY\n'
    source += b''.join(b'#define '+k+b' '+v+b'\n' for k,v in edges.items())
    same(source+b'\n'.join(k+b';' for k in keys)+b'\n', expected)

same(b'''#define A1 LEAF
#define LEAF 1
#define PASTE(a,b) a##b
#define NEST(x) PASTE(A,x)
#define SPELL_(x) #x
#define SPELL(x) SPELL_(x)
#define EMPTY
#define AE EMPTY
#define FN(x) (x)
#define ID(x) x
#define SELF(x) x SELF
#define KEEP(x) x KEEP
SPELL_(A1)
SPELL(A1)
PASTE(A1,_tail)
NEST(A1)
PASTE(A,1)
ID(FN AE (2))
SELF(A1)(2)
KEEP(AE)(2)
NEST(AE)
#undef LEAF
#define LEAF 7
ID(A1)
PASTE(A,1)
#undef LEAF
#define LEAF
ID(A1) after
''', [b'"A1"',b'"1"',b'A1_tail',b'1',b'1',b'(',b'2',b')',
      b'1',b'SELF',b'(',b'2',b')',b'KEEP',b'(',b'2',b')',b'A',b'7',b'7',b'after'])

same(b"""#define A B
#define B leaf
#define ID(x) x
#define RAW(x) #x
#define SPELL(x) RAW(x)
#define QUOTED_SPACE(x) RAW(first x last)
#define QUOTED_TOUCH(x) RAW((x))
#define SEP(x) x'a'
#define CAT(a,b) a##b
#define AGAIN(a,b) CAT(a,b)
#define APPLY(f) f()
#define SELF(x) x SELF
#define xx x
#define PASTED_NAME ordinary
#define PREFIX L
RAW(A)
SPELL(A)
QUOTED_SPACE(A)
QUOTED_TOUCH(A)
CAT(A,_tail)
AGAIN(A,_tail)
AGAIN(A,)
AGAIN(,A)
AGAIN(xx,xx)
CAT(PASTED_,NAME)
APPLY(A)
SELF(A)(2)
ID(A)()
SEP(PREFIX)
#define leaf 29
ID(A)
#undef leaf
ID(A)
""", [b'"A"', b'"leaf"', b'"first leaf last"', b'"(leaf)"', b'A_tail', b'leaf_tail',
       b'leaf', b'leaf', b'x', b'ordinary', b'leaf', b'(', b')',
       b'leaf', b'SELF', b'(', b'2', b')', b'leaf', b'(', b')', b'L', b"'a'", b'29', b'leaf'])
for size in (1, 2, 9, 127):
    links = [f'NAME{i}' for i in range(size)]+['_leaf']
    source = b'#define ID(x) x\n' + b''.join(
        f'#define {x} {y}\n'.encode() for x,y in zip(links,links[1:]))
    same(source+b'ID(NAME0)\n', [b'_leaf'])

same(b"""#define A F
#define B A
#define F(x) ((x)+1)
#define ID(x) x
#define RAW(x) #x
#define SPELL(x) RAW(x)
#define JOIN(a,b) a##b
#define PASTE_CALL(a,b,x) a##b(x)
#define CALL_BODY(x) B(x)
#define CALL_ARGUMENT(x) B x
A(2)
B /* separator */ (3)
A(A(2))
ID(B(A(4)))
RAW(A(3))
RAW(A)
SPELL(A(3))
JOIN(A,_tail)
#define NAME_ALIAS F
PASTE_CALL(NAME_,ALIAS,5)
CALL_BODY(7)
CALL_ARGUMENT((8))
#undef F
#define F(x) x F
A(2)(3)
ID(A(4))(5)
#undef F
#define F(x) RAW(B)
A(9)
#undef F
#define F(...) __VA_ARGS__
B(3,4)
#undef F
#define F 73
ID(A)
#undef F
ID(A)
""", [b'(',b'(',b'2',b')',b'+',b'1',b')',
       b'(',b'(',b'3',b')',b'+',b'1',b')',
       b'(',b'(',b'(',b'(',b'2',b')',b'+',b'1',b')',b')',b'+',b'1',b')',
       b'(',b'(',b'(',b'(',b'4',b')',b'+',b'1',b')',b')',b'+',b'1',b')',
       b'"A(3)"',b'"A"',b'"((3)+1)"',b'A_tail',
       b'(',b'(',b'5',b')',b'+',b'1',b')',
       b'(',b'(',b'7',b')',b'+',b'1',b')',
       b'(',b'(',b'8',b')',b'+',b'1',b')',
       b'2',b'F',b'(',b'3',b')',b'4',b'F',b'(',b'5',b')',
       b'"B"',b'3',b',',b'4',b'73',b'F'])

# Each graph edge has an independent spelling; the callable terminal
# uses the current binding, not a cached definition pointer.
for size in (1, 2, 9, 127):
    names = [f'NAME{i}' for i in range(size)]+['F']
    data = b'#define F(x) x\n'+b''.join(
        f'#define {x} {y}\n'.encode() for x,y in zip(names,names[1:]))
    same(data+b'NAME0(19)\n', [b'19'])

same(b"""#define SPARE 7
#define G ( 7U )
#define B G
#define A B
#undef SPARE
#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define FN(x) raw_call(x)
#define ID(x) x
#define PASTE(a,b) a##b
#define JOIN(a,b) PASTE(a,b)
RAW(G)
FORWARD(A)
FN G
ID(FN G)
PASTE(G,_tail)
JOIN(G,)
JOIN(,G)
#define G (    7U   )
FORWARD(G)
#if defined(A) && (A / 2 == 3u) && !(-1 < A) && !((1 ? -1 : A) < 0)
selected
#endif
A
ID(A)
#define BODY() A
BODY()
#undef G
#define G 9
A
ID(A)
#undef G
A
ID(A)
#define LIMIT (123456789012345)
#if LIMIT == 123456789012345
limit
#endif
#define COMMENT (1) // outside the group
COMMENT
""", [b'"G"',b'"( 7U )"',b'FN',b'(',b'7U',b')',b'raw_call',b'(',b'7U',b')',
       b'G_tail',b'(',b'7U',b')',b'(',b'7U',b')',b'"( 7U )"',b'selected',
       b'(',b'7U',b')',b'(',b'7U',b')',b'(',b'7U',b')',b'9',b'9',b'G',b'G',
       b'limit',b'(',b'1',b')'])
wide_group = b'#define G ('+b' '*16384+b'7U'+b'\t'*16384+b')\n'
wide_group += b'#define RAW(x) #x\n#define F(x) RAW(x)\n#define ID(x) x\nG G\nF(G)\nID(G)\n'
same(wide_group, [b'(',b'7U',b')',b'(',b'7U',b')',b'"( 7U )"',b'(',b'7U',b')'])
assert len(run(cozaic+flags,data=wide_group,settings=clean).stdout)<64
invalid_group_flag = run(cozaic+['-DG=(7)']+flags,data=b'G\n',status=1,settings=clean)
assert not invalid_group_flag.stdout and b'invalid command-line integer macro' in invalid_group_flag.stderr

same(b"""#define PAD0 (-3)
#define PAD1 ( -3)
#define PAD2 (- 3)
#define PAD3 (-3 )
#define PAD4 ( - 3 )
#define N ( - 001U )
#define A N
#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define ID(x) x
#define PASTE_(a,b) a##b
#define PASTE(a,b) PASTE_(a,b)
FORWARD(PAD0)
FORWARD(PAD1)
FORWARD(PAD2)
FORWARD(PAD3)
FORWARD(PAD4)
RAW(N)
FORWARD(A)
PASTE_(N,_tail)
PASTE(N,)
PASTE(,N)
#if defined(N) && !(A < 0) && !( (1 ? -1 : N) < 0 ) && A + 1 == 0
unsigned_group
#endif
#if -(A) == 1
primary_group
#endif
N-N
#define N (   -  001U   )
FORWARD(A)
#undef N
#define N (-1)
#if (1 ? -1 : A) < 0 && A == -1
signed_group
#endif
-A
FORWARD(A)
#undef N
#define N 7
A
ID(A)
""", [b'"(-3)"', b'"( -3)"', b'"(- 3)"', b'"(-3 )"', b'"( - 3 )"',
       b'"N"', b'"( - 001U )"', b'N_tail',
       b'(',b'-',b'001U',b')',b'(',b'-',b'001U',b')',
       b'unsigned_group',b'primary_group',b'(',b'-',b'001U',b')',b'-',b'(',b'-',b'001U',b')',
       b'"( - 001U )"',b'signed_group',b'-',b'(',b'-',b'1',b')',b'"(-1)"',b'7',b'7'])
invalid_signed_group_flag = run(cozaic+['-DG=(-1)']+flags,data=b'G\n',status=1,settings=clean)
assert not invalid_signed_group_flag.stdout and b'invalid command-line integer macro' in invalid_signed_group_flag.stderr

minimum_group = b"""#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define RAW_PASTE(a,b) a##b
#define PASTE(a,b) RAW_PASTE(a,b)
#define CAT(a,b) a##b
#define ID(x) x
#define MIN (-0xE   -  3 )
#define ALIAS MIN
#define BODY() ALIAS
RAW(MIN)
FORWARD(ALIAS)
RAW_PASTE(MIN,_tail)
PASTE(MIN,)
PASTE(,MIN)
CAT(M,IN)
ALIAS
BODY()
ID(ALIAS)
#define MIN (-0xE - 3  )
FORWARD(MIN)
#if !(defined(ALIAS) && ALIAS == -17 && -ALIAS == 17 && ALIAS*2 == -34)
wrong_group
#endif
#undef MIN
#define MIN (- 1u - 3U)
FORWARD(ALIAS)
#if ALIAS + 4 == 0 && !((1 ? -1 : ALIAS) < 0)
unsigned_difference
#endif
#undef MIN
#define MIN (-1-2)
#if (1 ? -1 : ALIAS) < 0 && ALIAS == -3
signed_difference
#endif
#undef MIN
#define MIN 7
ALIAS
ID(ALIAS)
"""
edge_tokens = [b'(',b'-',b'0xE',b'-',b'3',b')']
same(minimum_group,[b'"MIN"',b'"(-0xE - 3 )"',b'MIN_tail',*edge_tokens*6,
                    b'"(-0xE - 3 )"',b'"(- 1u - 3U)"',b'unsigned_difference',
                    b'signed_difference',b'7',b'7'])
canonical_edge = run(cozaic+flags,data=minimum_group,settings=clean).stdout
assert canonical_edge.count(b'(-0xE -3)')==6 and b'(-0xE-3)' not in canonical_edge
joined = run(gcc+flags,data=b'#define G (-0xE-1)\nG\n').stdout
assert token.findall(joined)==[b'(',b'-',b'0xE-1',b')']
wide_minimum_spaces = [b' '*8192,b'\t'*8192,b' '*8192,b'\t'*8192,b' '*8192]
minimum_shape = b''.join(t+s for t,s in zip(edge_tokens,wide_minimum_spaces))+b')'
min_forward = b'#define RAW(x) #x\n#define FORWARD(x) RAW(x)\n'
large_minimum = b'#define G '+minimum_shape+b'\n'+min_forward+b'G\nFORWARD(G)\n'
same(large_minimum,[*edge_tokens,b'"( - 0xE - 3 )"'])
assert len(run(cozaic+flags,data=large_minimum,settings=clean).stdout)<64

# Forwarding observes all five whitespace boundaries independently;
# redefinition permits different widths at the same positions.
shape_probe=min_forward
shape_want=[]
parts = [b'(',b'-',b'3',b'-',b'5',b')']
def spaced(shape, gap):
    return b''.join(t+(gap if shape&(1<<j) else b'') for j,t in enumerate(parts))
for i in range(32):
    key=f'G{i}'.encode()
    shape_probe+=b'#define '+key+b' '+spaced(i,b' ') +b'\n#define '+key+b' '+spaced(i,b'\t  ')+b'\n'
    shape_probe+=b'FORWARD('+key+b')\n'
    shape_want.append(b'"'+spaced(i,b' ')+b'"')
same(shape_probe,shape_want)

minimum_values = (
    (b'0',0,False), (b'1',1,False), (b'011',9,False),
    (b'123',123,False), (b'0xE',14,False), (b'9223372036854775807',(1<<63)-1,False),
    (b'1U',1,True), (b'0x8000000000000000',1<<63,True),
    (b'0xffffffffffffffffU',(1<<64)-1,True),
    (b'01777777777777777777777u',(1<<64)-1,True),
    (b'18446744073709551615U',(1<<64)-1,True),
)
matrix=b'#define ALIAS G\n'
matrix_want=[]
for a_spell,a_value,a_unsigned in minimum_values:
    for b_spell,b_value,b_unsigned in minimum_values:
        is_unsigned=a_unsigned or b_unsigned
        amount=a_value+b_value
        if not is_unsigned and amount>1<<63:
            continue
        if is_unsigned:
            expect=f'{(-amount)% (1<<64)}ULL'
        elif amount==1<<63:
            expect='(-9223372036854775807LL-1)'
        else:
            expect=f'-{amount}LL'
        word=f'difference_{len(matrix_want)}'
        matrix+=b'#define G (-'+a_spell+b' - '+b_spell+b')\n'
        matrix+=f'#if ALIAS == {expect} && ((1 ? -1 : ALIAS) < 0) == {int(not is_unsigned)}\n{word}\n#endif\n#undef G\n'.encode()
        matrix_want.append(word.encode())
same(matrix,matrix_want)
same(b"""#define G (-9223372036854775807-2)
#if 0 && G
not_selected
#elif (1 ? -1 : G) < 0
type_only
#endif
""",[b'type_only'])
invalid_minimum_flag = run(cozaic+['-DG=(-1-2)']+flags,data=b'G\n',status=1,settings=clean)
assert not invalid_minimum_flag.stdout and b'invalid command-line integer macro' in invalid_minimum_flag.stderr

iso646 = (fixture/'local/iso646.h').read_bytes()
operator_uses = b"""#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define RAW_PASTE(a,b) a##b
#define PASTE(a,b) RAW_PASTE(a,b)
#define ROOT LEAF
#define LEAF and
#define L &
#define U |
#define u8 ^
RAW(ROOT)
FORWARD(ROOT)
RAW_PASTE(ROOT,_tail)
RAW_PASTE(R,OOT)
PASTE(ROOT,)
PASTE(bitand,bitand)
PASTE(bitand,=)
PASTE(,ROOT)
L'a' U"x" u8"y"
#if defined(ROOT) and not defined(MISSING) and (1 not_eq 2) and (1 or(0 ROOT(1/0)))
direct
#endif
#undef and
#define and ||
#if 0 ROOT 1
late
#endif
FORWARD(ROOT)
#undef and
#define and 7
FORWARD(ROOT)
#undef and
ROOT
"""
operator_expected = [b'"ROOT"',b'"&&"',b'ROOT_tail',b'&&',b'&&',b'&&',b'&=',b'&&',
                     b"L'a'",b'U"x"',b'u8"y"',b'direct',b'late',b'"||"',b'"7"',b'and']
same(iso646+operator_uses,operator_expected)
same(b'#define F(x) x\n#define X &\n#define A X\nF(&A&)\nF(&&A&&)\n',
     [b'&',b'&',b'&',b'&&',b'&',b'&&'])
same(b'#define OP &=\n#define OP &= // Tails do not change the token.\nOP\n',[b'&='])
same(b'#if 0\n#define BAD & &\n#endif\nok\n',[b'ok'])
invalid_operator_flag=run(cozaic+['-DOP=^']+flags,data=b'OP\n',status=1,settings=clean)
assert not invalid_operator_flag.stdout and b'invalid command-line integer macro' in invalid_operator_flag.stderr

# For each allowed replacement, independently retokenize the two
# seams and check that we add a space if and only if it is needed.
spellings = (b'&',b'&&',b'&=',b'|',b'||',b'|=',b'!',b'!=',b'^',b'^=',b'~')
lefts = (b'',b'&',b'&&',b'&&&',b'&&&&',b'&=',b'|',b'||',b'|||',b'|=',b'!',b'^',b'~',b'=',b'(')
rights = (b'',b'=',b'&',b'&&',b'&=',b'|',b'||',b'|=',b'!',b'^',b'~',b')',b'.')
seam_cases=0
for index,spelling in enumerate(spellings):
    source = b'#define OP '+spelling+b'\n#define A OP\n'
    wants = []
    for j,left in enumerate(lefts):
        for k,right in enumerate(rights):
            name=b'A' if (index+j+k)&1 else b'OP'
            source+=left+name+right+b'\n'
            left_tokens,right_tokens=token.findall(left),token.findall(right)
            before=b' ' if token.findall(left+spelling)!=left_tokens+[spelling] else b''
            after=b' ' if token.findall(spelling+right)!=[spelling]+right_tokens else b''
            wants.append(left+before+spelling+after+right)
    # Both the expected C11 token sequence and exact minimal fences.
    same(source)
    got=run(cozaic+flags,data=source,settings=clean).stdout.strip().splitlines()
    assert got==wants,(spelling,[(a,b) for a,b in zip(got,wants) if a!=b][:4])
    seam_cases+=len(wants)


rescan_alias_outside = (
    (b'#define A B\n#define B A\n#define F() A\nF()\n', [b'A'], b'cyclic object alias'),
    (b'#define F(x) x\n#define A F\nA\n', [b'F'], b'same token cursor'),
    (b'#define F(x) x\n#define A F\n#define ID(x) x\nID(A)(2)\n', [b'2'], b'same token cursor'),
    (b'#define F(x) x\n#define A F\n#define CALL(g) g(2)\nCALL(A)\n', [b'2'], b'same token cursor'),
    (b'#define F(x) x\n#define A F\n#define HEAD() A\nHEAD()(2)\n', [b'2'], b'same token cursor'),
    (b'#define F(x) x\n#define A F\n#define HEAD(x) A(x\nHEAD(2))\n', [b'2'], b'unterminated function macro invocation'),
    (b'#define G(x) x\n#define F(x) G\n#define A F\nA(1)(2)\n', [b'2'], b'crossing a replacement boundary'),
    (b'#define F(x) x\n#define A F\nA\n(2)\n', [b'2'], b'multiline function macro invocation'),
    (b'#define A SELF\n#define SELF(x) A\nSELF(1)(2)\n', [b'SELF',b'(',b'2',b')'], b'active function macro'),
    (b'#define A SELF\n#define SELF(x) A(x)\nA(2)\n', [b'SELF',b'(',b'2',b')'], b'active function macro'),
)
for data, expected, _ in rescan_alias_outside:
    assert token.findall(run(gcc+flags,data=data).stdout) == expected, data

if a.reference_root:
    def line(file, prefix, contains):
        rows = [row for row in (root/'usr/include'/file).read_bytes().splitlines()
                if row.startswith(prefix) and contains in row]
        assert len(rows) == 1, (file, contains, rows)
        return rows[0]+b'\n'

    event = 'event2/util.h'
    probe = line(event,b'#if ',b'defined(EVENT__SIZEOF_VOID__) && !defined(EVENT__SIZEOF_VOID_P)')
    probe += line(event,b'#define ',b'EVENT__SIZEOF_VOID_P EVENT__SIZEOF_VOID__')+b'#endif\n'
    probe += b'#ifdef EVENT__HAVE_UINTPTR_T\nnative\n'
    probe += line(event,b'#elif ',b'EVENT__SIZEOF_VOID_P <= 4')+b'small\n'
    probe += line(event,b'#elif ',b'EVENT__SIZEOF_VOID_P <= 8')+b'normal\n#else\nother\n#endif\n'
    for size,want in ((4,b'small'),(8,b'normal'),(9,b'other')):
        same(f'#define EVENT__SIZEOF_VOID__ {size}\n'.encode()+probe,[want])
    same(b'#define EVENT__SIZEOF_VOID__ 4\n#define EVENT__SIZEOF_VOID_P 8\n'+probe,[b'normal'])

    probe = line('limits.h',b'#define ',b'LONG_MAX __LONG_MAX')
    probe += line('limits.h',b'#if ',b'LONG_MAX == 0x7fffffffL')+b'narrow\n#else\nwide\n#endif\n'
    same(b'#define __LONG_MAX 0x7fffffff\n'+probe,[b'narrow'])
    same(b'#define __LONG_MAX 0x80000000\n'+probe,[b'wide'])

    lzma = 'lzma/version.h'
    probe = line(lzma,b'#define ',b'LZMA_VERSION_STABILITY LZMA_VERSION_STABILITY_STABLE')
    for branch,out in ((b'#if ',b'ALPHA'),(b'#elif ',b'BETA'),(b'#elif ',b'STABLE')):
        probe += line(lzma,branch,b'LZMA_VERSION_STABILITY == LZMA_VERSION_STABILITY_'+out)+out+b'\n'
    probe += b'#endif\n'
    names = [b'LZMA_VERSION_STABILITY_'+suffix for suffix in (b'ALPHA',b'BETA',b'STABLE')]
    for stable,out in ((0,b'ALPHA'),(1,b'BETA'),(2,b'STABLE')):
        head = b''.join(b'#define '+n+b' '+str(i).encode()+b'\n'
                       for n,i in zip(names,(0,1,stable)))
        same(head+probe,[out])

    cap = 'linux/capability.h'
    capability_defs = line(cap,b'#define CAP_CHECKPOINT_RESTORE',b'40')
    capability_defs += line(cap,b'#define CAP_LAST_CAP',b'CAP_CHECKPOINT_RESTORE')
    capability_defs += line(cap,b'#define cap_valid(',b'CAP_LAST_CAP')
    same(capability_defs+b'cap_valid(41)\ncap_valid(CAP_LAST_CAP)\n')

    # The compatibility spellings are live in the full pinned headers.
    # Extract just their single-line function and alias definitions.
    stdint = 'stdint.h'
    grouped_defs = line(stdint,b'#define INT32_MAX ',b'(0x7fffffff)')
    grouped_defs += line(stdint,b'#define UINT32_MAX ',b'(0xffffffffu)')
    grouped_defs += line(stdint,b'#define INT_LEAST32_MAX ',b'INT32_MAX')
    grouped_defs += line(stdint,b'#define UINT_LEAST32_MAX ',b'UINT32_MAX')
    private_include = root/'usr/lib/gcc'/target/version/'include'
    system = [f'--sysroot={root}','-nostdinc','-isystem',str(root/'usr/include'),
              '-isystem',str(private_include)]
    bits = (fixture/'local/fcntl_bits.h').read_bytes()
    assert bits==(root/'usr/include/bits/fcntl.h').read_bytes()
    uses=b'O_DIRECTORY\nO_CLOEXEC\nO_NDELAY\nF_GETFD\nF_GETLK\n'
    want=[b'0200000',b'02000000',b'04000',b'1',b'5']
    full=run(gcc+system+flags,data=b'#include <fcntl.h>\n'+uses).stdout
    assert token.findall(b'\n'.join(full.strip().splitlines()[-5:]))==want
    same(bits+uses,want)
    assert iso646==(root/'usr/include/iso646.h').read_bytes()
    ops = run(gcc+system+flags,data=b'#include <iso646.h>\n#include <iso646.h>\n'+operator_uses).stdout
    assert token.findall(ops)==operator_expected
    grouped_use = b"""#if INT_LEAST32_MAX == 0x7fffffff && !(-1 < UINT_LEAST32_MAX)
selected
#endif
#define RAW(x) #x
#define FORWARD(x) RAW(x)
FORWARD(INT_LEAST32_MAX)
FORWARD(UINT_LEAST32_MAX)
"""
    full = run(gcc+system+flags,data=b'#include <stdint.h>\n'+grouped_use).stdout
    want = [b'selected', b'"(0x7fffffff)"', b'"(0xffffffffu)"']
    assert token.findall(b'\n'.join(full.strip().splitlines()[-3:])) == want
    same(grouped_defs+grouped_use,want)
    minimum_defs = b''.join(line(stdint,f'#define {key} '.encode(),value)
        for key,value in (
            ('INT8_MIN',b'(-1-0x7f)'), ('INT16_MIN',b'(-1-0x7fff)'),
            ('INT32_MIN',b'(-1-0x7fffffff)'), ('INT64_MIN',b'(-1-0x7fffffffffffffff)'),
            ('INT64_MAX',b'(0x7fffffffffffffff)'), ('UINT64_MAX',b'(0xffffffffffffffffu)'),
            ('INT_LEAST32_MIN',b'INT32_MIN'), ('INTMAX_MIN',b'INT64_MIN'),
        ))
    minimum_use = min_forward+b"""#if INT8_MIN == -128 && INT16_MIN == -32768 && INT_LEAST32_MIN == (-2147483647-1) && INTMAX_MIN == (-9223372036854775807LL-1)
minimum
#endif
FORWARD(INT_LEAST32_MIN)
FORWARD(INTMAX_MIN)
FORWARD(UINT64_MAX)
"""
    assert (fixture/'local/minimum_group.h').read_bytes().startswith(minimum_defs)
    full = run(gcc+system+flags,data=b'#include <stdint.h>\n'+minimum_use).stdout
    want = [b'minimum',b'"(-1-0x7fffffff)"',b'"(-1-0x7fffffffffffffff)"',b'"(0xffffffffffffffffu)"']
    assert token.findall(b'\n'.join(full.strip().splitlines()[-4:])) == want
    same(minimum_defs+minimum_use,want)
    for header,key,value in (
        ('limits.h',b'SHRT_MIN',b'(-1-0x7fff)'),
        ('limits.h',b'INT_MIN',b'(-1-0x7fffffff)'),
        ('math.h',b'FP_ILOGBNAN',b'(-1-0x7fffffff)'),
    ):
        use = min_forward+b'FORWARD('+key+b')\n'
        full = run(gcc+system+flags,data=b'#include <'+header.encode()+b'>\n'+use).stdout
        want = [b'"'+value+b'"']
        assert token.findall(full.strip().splitlines()[-1]) == want
        same(line(header,b'#define '+key+b' ',value)+use,want)
    named_limit = line('limits.h',b'#define LONG_MIN ',b'(-LONG_MAX-1)')
    same(named_limit+b'#define LONG_MAX 7\n'+min_forward+b'FORWARD(LONG_MIN)\n',[b'"(-7-1)"'])

    signed_err = line('ncurses.h',b'#define ERR ',b'(-1)')
    signed_bad = line('eti.h',b'#define\tE_BAD_ARGUMENT',b'(-2)')
    signed_thread = line('pthread.h',b'#define PTHREAD_BARRIER_SERIAL_THREAD ',b'(-1)')
    signed_use = b"""#if ERR == -1 && E_BAD_ARGUMENT == -2 && PTHREAD_BARRIER_SERIAL_THREAD == -1
negative_values
#endif
#define RAW(x) #x
#define FORWARD(x) RAW(x)
FORWARD(ERR)
FORWARD(E_BAD_ARGUMENT)
FORWARD(PTHREAD_BARRIER_SERIAL_THREAD)
"""
    full_signed = run(gcc+system+flags,
                      data=b'#include <ncurses.h>\n#include <eti.h>\n#include <pthread.h>\n'+signed_use).stdout
    want_signed = [b'negative_values',b'"(-1)"',b'"(-2)"',b'"(-1)"']
    assert token.findall(b'\n'.join(full_signed.strip().splitlines()[-4:])) == want_signed
    same(signed_err+signed_bad+signed_thread+signed_use,want_signed)

    evp = 'openssl/evp.h'
    callable_defs = line(evp,b'#define EVP_MD_CTX_get_type(',b'EVP_MD_get_type')
    callable_defs += line(evp,b'#define EVP_MD_CTX_type ',b'EVP_MD_CTX_get_type')
    callable_defs += line(evp,b'#define EVP_MD_CTX_get_block_size(',b'EVP_MD_get_block_size')
    nameser = 'arpa/nameser.h'
    nameser_defs = line(nameser,b'#define NS_PUT32(',b'ns_put32')
    nameser_defs += line(nameser,b'#define\tPUTLONG',b'NS_PUT32')
    for header, definitions, call, want in (
        (evp, callable_defs, b'EVP_MD_CTX_type(ctx)',
         [b'EVP_MD_get_type',b'(',b'EVP_MD_CTX_get0_md',b'(',b'ctx',b')',b')']),
        (nameser, nameser_defs, b'PUTLONG(v, cursor)',
         [b'ns_put32',b'(',b'(',b'v',b')',b',',b'(',b'(',b'cursor',b')',b'+=',b'4',b')',b'-',b'4',b')']),
    ):
        use = b'#define CALL(x) x\nCALL('+call+b')\n'
        actual = run(gcc+system+flags,
                     data=b'#include <'+header.encode()+b'>\n'+use).stdout
        assert token.findall(actual.strip().splitlines()[-1]) == want
        same(definitions+use,want)
        same(definitions+call+b'\n',want)

    sound = 'linux/soundcard.h'
    dump_alias = line(sound,b'#define SEQ_DUMPBUF',b'seqbuf_dump')
    definition = re.search(rb'(?m)^#define SEQ_WRPATCH2\([^\n]+\\\n[^\n]+\n',
                           (root/'usr/include'/sound).read_bytes())
    assert definition is not None
    # Compare the actual logical replacement list to GCC's full pinned
    # header, without claiming general phase 2 or C backend cast support.
    logical = definition[0].replace(bytes((92,10)), b'')
    use = b'SEQ_WRPATCH2(test_ptr, 4)\n'
    full_header = run(gcc+[f'--sysroot={root}','-nostdinc','-isystem',str(root/'usr/include')]+flags,
                      data=b'#include <linux/soundcard.h>\n'+use).stdout
    want = token.findall(full_header.strip().splitlines()[-1])
    assert want == [b'(',b'seqbuf_dump',b'(',b')',b',',b'write',b'(',b'seqfd',
                    b',',b'(',b'char',b'*',b')',b'(',b'test_ptr',b')',b',',b'4',b')',b')'], want
    same(dump_alias+logical+use, want)
    sound_defs = line(sound,b'#define SOUND_MIXER_NONE',b'31')
    sound_defs += line(sound,b'#define SOUND_MIXER_ENHANCE',b'SOUND_MIXER_NONE')
    sound_defs += line(sound,b'#define MIXER_READ(',b'_SIOR')
    uses = line(sound,b'#define SOUND_MIXER_READ_ENHANCE',b'MIXER_READ')
    same(sound_defs+uses.split(None,2)[2], [b'_SIOR',b'(',b"'M'",b',',b'31',b',',b'int',b')'])

    curses = 'ncurses_dll.h'
    curses_defs = line(curses,b'# define NCURSES_EXPORT_GENERAL_IMPORT',b'NCURSES_EXPORT_GENERAL_IMPORT')
    curses_defs += line(curses,b'# define NCURSES_IMPEXP',b'NCURSES_EXPORT_GENERAL_IMPORT')
    curses_defs += line(curses,b'#define NCURSES_EXPORT(',b'NCURSES_IMPEXP')
    same(curses_defs+b'NCURSES_EXPORT(int) value;\n', [b'int',b'NCURSES_API',b'value',b';'])
else:
    capability_defs = dump_alias = callable_defs = grouped_defs = b''



definitions = b'''#define ID(x) x
#define INC(x) ((x)+1)
#define APPLY(f,x) f(x)
#define TWICE(x) ((x)+(x))
#define DROP(unused) 7
#define EMPTY()
#define V 4
'''
same(definitions+b'''ID(ID(V))
TWICE(APPLY(INC,7))
DROP(APPLY(BAD,1,2))
EMPTY() V
ID(/* A comma, inside a comment */ (1,2))
ID('(')
ID("V,)))")
int INC;
INC /* gap */ (1)
#if defined(INC) && !INC
true
#endif
#define A(x) x A
#define B(x) C(x)
#define C(x) B(x)
A(A)(7)
B(5)
#define SEP(x,y) x y
SEP(+,+)
SEP(/,*)
SEP(.,4)
SEP(L,"n")
SEP(<,:)
SEP(<<,=)
SEP(>>,=)
SEP(.,.) .
SEP(%,:)
#define QUOTE(x) "x"
QUOTE(V)
#define UNUSED(x,y) x
UNUSED(3,)
#define SAMPLE(k) k
#define NUMERIC 2
#undef SAMPLE
#define ALT(k) INC(k)
#undef NUMERIC
#undef INC
#define INC(k) ((k)+2)
ALT(3)
#define OLD 1
#define MOVED(x /* parameter spacing */) NEXT(x)
#undef OLD
#define NEXT(n) ((n)+1)
MOVED(5)
#define ID(x) x
ID(1)
''')

rng = random.Random(81655)

def term(depth):
    if not depth or rng.randrange(3) == 0:
        return rng.choice(('1', '002', 'V', '(1, 3)'))
    item = term(depth-1)
    return rng.choice(('ID(%s)', 'INC(%s)', 'TWICE(%s)', 'APPLY(INC,%s)')) % item

for _ in range(6):
    same(definitions+(''.join(term(4)+'\n' for _ in range(32))).encode())

variadic_definitions = b"""#define PACK(...) __VA_ARGS__
#define FORWARD(f, ...) f(__VA_ARGS__)
#define KEEP(x, ...) x
#define DOUBLE(...) [__VA_ARGS__] [__VA_ARGS__]
#define CAPACITY(a,b,c,d,e,f,g,h,...) h __VA_ARGS__
#define SIMPLE(x) [(x)]
#define NUMBER 7u
"""
same(variadic_definitions+b"""PACK() PACK(,) PACK(,,)
PACK((1,2), '(', "a,b)")
PACK(PACK(1,2),3)
DOUBLE(,NUMBER,, PACK((4,5),6))
FORWARD(SIMPLE, (NUMBER,2))
FORWARD(PACK, FORWARD(PACK,1,2),3)
FORWARD(PACK,)
KEEP(7, /* explicit empty argument */ )
KEEP(7, SIMPLE(1,2), FORWARD(PACK))
KEEP(,)
CAPACITY(0,1,2,3,4,5,6,NUMBER, PACK(8,9))
#define LOOP(...) __VA_ARGS__ LOOP
LOOP(LOOP)(2)
#define A(...) B(__VA_ARGS__)
#define B(...) A(__VA_ARGS__)
A((0,1),2)
#define OMIT()
#define OMIT_VA(...)
OMIT() OMIT_VA()
FORWARD(PACK, OMIT_VA())
#define AFFIX(...) ~ __VA_ARGS__ ~
AFFIX()
#ifdef PACK
found
#endif
#undef PACK
#define PACK(...) [__VA_ARGS__]
PACK(9,)
""")

def pack(depth):
    if not depth or rng.randrange(3) == 0:
        return rng.choice(('', '1u', 'NUMBER', '(1, 3)', "'('", '"foo,bar)"'))
    tail = ','.join(pack(depth-1) for _ in range(rng.randrange(1,4)))
    return rng.choice(('PACK(%s)', 'FORWARD(PACK,%s)', 'DOUBLE(%s)', 'KEEP(7,%s)')) % tail

for _ in range(4):
    same(variadic_definitions+(''.join(pack(3)+'\n' for _ in range(32))).encode())

stringify_definitions = b"""#define S(x) #x
#define X(x) S(x)
#define V(...) #__VA_ARGS__
#define VX(...) V(__VA_ARGS__)
#define TWOS(x) #x #x
#define MIX(x) #x x #x
#define ID(x) x
#define PASS(x) ID(#x)
#define NEST(x) S(#x)
#define DIG(x) %:x
#define SEP(a,b) S(a+b)
#define NSEP(x) SEP(x,3)
#define E()
#define P() z E()
#define Z
#define N 7u
#define ARGWRONG(x) x
#define DISCARD(x) 6
#define LAZY(x) DISCARD(#x)
"""
same(stringify_definitions+br"""S(N) X(N) TWOS(N) MIX(N)
S(/**/ /* empty */) S(  a/**/+  b  )
S( "a  b\\c\"" '\n' '"' L'a' u8"tag" )
S("\u03B1") S(##) DIG(a=b) DIG()
S(ARGWRONG(1,2)) LAZY(S(BAD(1,2)))
V() V(,) V(a , b, c) V(a/**/,/**/b)
#define T(x,...) #x #__VA_ARGS__
T( x , ) T( , (b,c), d)
PASS("p") NEST(a/**/+b) X(V()) VX(N, X(N))
X(a E()+b) X(a+E() b) X(a+Z+b) X(a+P()+b)
SEP(P(),3) NSEP(P()) SEP(E() x E(), 3)
X(P() E()P()) X(ID(E() x E())+b)
#if 0
#define REJECT(x) # nonparam
#endif
""")

def spelled(depth):
    if not depth or rng.randrange(4) == 0:
        return rng.choice(('E()', 'P()', 'Z', 'N', '7u', 'beta', '"a  b"', "'('", 'call(1,2)'))
    x = spelled(depth-1)
    if rng.randrange(3) == 0:
        return rng.choice(('ID(%s)', 'PASS(%s)', 'NEST(%s)', 'MIX(%s)', '(%s)')) % x
    y = spelled(depth-1)
    a, b = (rng.choice(('', ' ', '\t', '/**/', '/**/  ')) for _ in range(2))
    return rng.choice(('(%s+%s)', 'SEP(%s,%s)', 'VX(%s,%s)', 'V(%s,%s)')) % (x+a,b+y)

for _ in range(6):
    same(stringify_definitions+(''.join(rng.choice(('X(%s)\n','V(%s)\n','VX(%s)\n','NEST(%s)\n'))
                               % spelled(3) for _ in range(32))).encode())

paste_definitions = b"""#define CAT(a,b) a ## b
#define DCAT(a,b) a %:%: b
#define XCAT(a,b) CAT(a,b)
#define VCAT(a,...) a ## __VA_ARGS__
#define PAIR(a,b,c,d) a ## b c %:%: d
#define N 3
#define N4 9u
#define CALL(a,b,x) a ## b(x)
#define INC(x) ((x)+1u)
#define STR(x) #x
#define SHOW(x) STR(x)
#define BOTH(a,b) (a ## b) a #a
#define EDGE(a,b) (a##b)
#define QUOTE_PREFIX(x) CAT(u8,#x)
"""
same(paste_definitions+br"""CAT(N,4) XCAT(N,4u) BOTH(N,4)
CAT(a b,c d) XCAT(a N,4u b) VCAT(a,b, c)
CAT(,N) CAT(N,) CAT(,)
DCAT(%,:) DCAT(%,>) DCAT(<,<) CAT(<,<=) CAT(1e,+)
CAT(L,'a') CAT(u8,"raw") QUOTE_PREFIX(alpha/**/+beta)
PAIR(a,b,c,d) PAIR(,a,b,) PAIR(,,,)
CALL(IN,C,4) DCAT(.,5)
SHOW(CAT(#,#)) SHOW(CAT(%,:%:)) SHOW(PAIR(a b,c d,e f,g h))
SHOW(EDGE( , a)) SHOW(EDGE(a , )) SHOW(EDGE(/*empty*/,))
SHOW(CAT(a  b,c/**/d)) SHOW(XCAT(a  N,4u/**/b))
#define SELF(a,b) a ## b(a,b)
SELF(SE,LF)
#if 0
#define HIDDEN(a,b,c,d) a ## b ## c ## d
#endif
""")

paste_cases = [('a', 'b'), ('N', '4'), ('+', '='), ('<', '<='), ('%', ':'),
               ('u8', '"tag"'), ('', 'q'), ('r', ''), ('', ''), ('.', '8'),
               ('1e', '+'), ('#', '#'), ('%', ':%:'), ('4', 'u')]
for _ in range(6):
    lines = []
    for _ in range(32):
        l, r = rng.choice(paste_cases)
        if l and rng.randrange(2):
            l = rng.choice(('a ', '(1,2) ', 'b/**/'))+l
        if r and rng.randrange(2):
            r += rng.choice((' z', ' (4,5)', '/**/x'))
        l, r = (rng.choice(('', ' ', '/**/'))+x+rng.choice(('', ' ', '/**/')) for x in (l,r))
        lines.append(rng.choice(('CAT(%s,%s)', 'DCAT(%s,%s)', 'SHOW(CAT(%s,%s))')) % (l,r))
    same(paste_definitions+('\n'.join(lines)+'\n').encode())

chain_definitions = paste_definitions + b"""#define C(a,b,c) a ## b ## c
#define X(a,b,c) C(a,b,c)
#define CD(a,b,c) a %:%: b ## c
#define CV(a,b,...) a ## b ## __VA_ARGS__
#define CQ(x) C(u,8,#x)
#define TWO(a,b,c,d,e) a ## b c ## d %:%: e
#define LINK(a,b,c) lead+a##b##c+tail
"""
same(chain_definitions+br"""C(N,4,u) X(N,4,u) C(%,:,%:) C(1,e,+)
C(a b,c d e,f g) C(a b,c d,f g)
C(a,,c) C(,q,c) C(a,b,) C(a,,) C(,b,) C(,,c) C(,,)
C(,a b,) C(a x,, y b) C(x, y z,)
CD(<,<,=) C(u,8,"x") CQ(a/**/+b)
CV(a,b,) CV(a,b,c, d) TWO(he,y,th,er,e)
SHOW(C(%,:,%:)) SHOW(LINK(,a,)) SHOW(LINK( ,a b,c ))
SHOW(C(a/**/+b,c d/**/e,f  g)) SHOW(CQ(a/**/+b))
""")

chain_cases = [('a','b','c'), ('N','4','u'), ('+','','='), ('<','<','='),
               ('u','8','"tag"'), ('','','q'), ('r','',''), ('','',''),
               ('','a b',''), ('a','b c','d'), ('a','b c d','e'),
               ('1','e','+'), ('%',':','%:')]
# Assemble only seams whose two reductions are admitted; interior
# tokens and boundary comments may vary without entering them.
for _ in range(6):
    lines = []
    for _ in range(32):
        l,m,r = rng.choice(chain_cases)
        if l and rng.randrange(2):
            l = rng.choice(('a ', '(1,2) ', 'b/**/'))+l
        if r and rng.randrange(2):
            r += rng.choice((' z', ' (4,5)', '/**/x'))
        l,m,r = (rng.choice(('', ' ', '/**/'))+x+rng.choice(('', ' ', '/**/')) for x in (l,m,r))
        lines.append(rng.choice(('C(%s,%s,%s)', 'CD(%s,%s,%s)', 'SHOW(C(%s,%s,%s))')) % (l,m,r))
    same(chain_definitions+('\n'.join(lines)+'\n').encode())

# The package's variadic-only definition is real CPP input, not a
# claim to compile the surrounding header or the resulting attribute.
if a.reference_root:
    fortify = (root/'usr/include/fortify/fortify-headers.h').read_bytes()
    source = re.findall(rb'^#define __fortify_access\(\.\.\.\) [^\n]+', fortify, re.M)
    assert len(source) == 1
    same(source[0]+b'\n__fortify_access(read_only,1,2)\n')
    ssl = (root/'usr/include/openssl/macros.h').read_bytes()
    source = re.findall(rb'^#define OPENSSL_MSTR(?:_HELPER)?\(x\) [^\n]+', ssl, re.M)
    assert len(source) == 2
    same(b'\n'.join(source)+b'\n#define VERSION 0x301u\nOPENSSL_MSTR(VERSION) OPENSSL_MSTR_HELPER(VERSION)\n')
    symcat = (root/'usr/include/symcat.h').read_bytes()
    direct = re.search(rb'^#define CONCAT2\(a,b\)[ \t]+a##b[ \t]*$', symcat, re.M)
    wrapped = re.search(rb'^#define XCONCAT2\(a,b\)[ \t]+CONCAT2\(a,b\)[ \t]*$', symcat, re.M)
    assert direct and wrapped
    same(direct[0]+b'\n'+wrapped[0]+b'\n'+
         b'#define N 3\n#define N4 9u\nCONCAT2(N,4) XCONCAT2(N,4u)\n')
    direct3 = re.search(rb'^#define CONCAT3\(a,b,c\)[ \t]+a##b##c[ \t]*$', symcat, re.M)
    wrapped3 = re.search(rb'^#define XCONCAT3\(a,b,c\)[ \t]+CONCAT3\(a,b,c\)[ \t]*$', symcat, re.M)
    assert direct3 and wrapped3
    same(direct3[0]+b'\n'+wrapped3[0]+b'\n'+
         b'#define N 3\n#define N4u 9u\nCONCAT3(N,4,u) XCONCAT3(N,4,u)\n')

# Delimiter validation still sees an ignored tail. It uses no tape
# storage, so this succeeds even past the retained-token capacity.
wide=b'0 '*9000
ignored=b'#define KEEP(x,...) x\nKEEP(7,'+wide+b')\n'
same(ignored)
at=len(ignored)//2
changed=ignored[:at]+ignored[at:].replace(b'0',b'(',1)
assert len(changed)==len(ignored) and changed!=ignored
r=run(cozaic+flags, data=changed, status=1, settings=clean)
assert not r.stdout and b'unterminated function macro invocation on this line' in r.stderr
r=run(cozaic+flags, data=b'#define PACK(...) __VA_ARGS__\nPACK('+wide+b')\n', status=1, settings=clean)
assert not r.stdout and b'function macro token capacity exceeded' in r.stderr
long_argument=b'"'+b'a'*72000+b'"'
same(stringify_definitions+b'LAZY('+long_argument+b')\n')
single = run(cozaic+flags, data=stringify_definitions+b'S('+long_argument+b')\n', settings=clean).stdout.strip()
assert single==b'"\\"'+long_argument[1:-1]+b'\\""'
for body, expected in (
    (b'#define BIG(x) #x #x\nBIG(', b'expanded source exceeds 128 KiB'),
    (b'#define BIG(x) ID(#x) ID(S(#x))\nBIG(', b'intermediate stringification exceeds 128 KiB'),
):
    r = run(cozaic+flags, data=stringify_definitions+body+long_argument+b')\n', status=1, settings=clean)
    assert not r.stdout and expected in r.stderr, r.stderr

# Fresh spelling may fill the existing 128 KiB arena, but the whole
# input need not contain that many bytes: each arg is still one ref.
short_name=b'a'*64000
long_name=b'a'*72000
body=b'#define DOUBLE_PASTE(x) x ## x\nDOUBLE_PASTE('
same(body+short_name+b')\n')
r=run(cozaic+flags, data=body+long_name+b')\n', status=1, settings=clean)
assert not r.stdout and b'intermediate token paste exceeds 128 KiB' in r.stderr
body=b'#define TRIPLE_PASTE(x) x ## x ## x\nTRIPLE_PASTE('
same(body+b'a'*43000+b')\n')
r=run(cozaic+flags, data=body+b'a'*45000+b')\n', status=1, settings=clean)
assert not r.stdout and b'intermediate token paste exceeds 128 KiB' in r.stderr

for invalid in (
    b'#define F(x,...) x\nF(7)\n',
    b'#define F(x,...) x\n#define WRAP(...) F(__VA_ARGS__)\nWRAP(7)\n',
    b'#define F(x,args...) x\n',
    b'#define F(...,x) x\n',
    b'#define F(...) __VA_OPT__(1)\n',
    b'#define F(x) __VA_ARGS__\n',
    b'#define S(x) #\n',
    b'#define S(x) %: nonparam\n',
    b'#define S(x) #(x)\n',
    b'#define F(x) ## x\n',
    b'#define F(x) x %:%:\n',
    b'#define CAT(a,b) a ## b\nCAT(+,/)\n',
    b'#define CAT(a,b) a ## b\nCAT(/,*)\n',
    # The same final spelling %:%: would be one token, but the
    # first reduction here is %: with %, an invalid intermediate.
    b'#define C(a,b,c) a ## b ## c\nC(%:,%,:)\n',
    b'#define C(a,b,c) a ## b ## c\nC(a,b,+)\n',
    b'#define C(a,b,c) a ## b ## c\nC(__VA_,ARGS__,x)\n',
    b'#define C(a,b,c) a ## b ## c\nC(__VA_,OPT__,x)\n',
):
    run(gcc+flags, data=invalid, status=1)

# Use the real system/UAPI macro and the actual iso volume identifier
# bounds. This is not a claim to compile the whole system header.
uapi = a.header.read_text()
line = re.findall(r'^#define ISODCL\(from, to\) [^\n]+', uapi, re.M)
assert len(line) == 1, a.header
field = re.search(r'char id\[ISODCL\((\d+),(\d+)\)\]', uapi)
assert field, a.header
lo, hi = map(int, field.groups())
makefile = '''app: macros.o variadic.o paste.o paste_chain.o alias.o function_alias.o function_name_alias.o callable_alias.o grouped.o driver.o
	$(LINKER) -o $@ $^
macros.o: macros.c
	$(COMPILER) -c $< -MMD
variadic.o: variadic.c
	$(COMPILER) -c $< -MMD
paste.o: paste.c
	$(COMPILER) -c $< -MMD
paste_chain.o: paste_chain.c
	$(COMPILER) -c $< -MMD
alias.o: alias.c
	$(COMPILER) -c $< -MMD
function_alias.o: function_alias.c
	$(COMPILER) -c $< -MMD
function_name_alias.o: function_name_alias.c
	$(COMPILER) -c $< -MMD
callable_alias.o: callable_alias.c
	$(COMPILER) -c $< -MMD
grouped.o: grouped.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include macros.d variadic.d paste.d paste_chain.d alias.d function_alias.d function_name_alias.d callable_alias.d grouped.d
'''
epoch = 1700000000
sources = ('macros.c', 'variadic.c', 'local/variadic.h', 'paste.c',
           'local/paste.h', 'paste_chain.c', 'local/paste_chain.h', 'alias.c', 'local/alias.h',
           'function_alias.c', 'local/function_alias.h', 'function_name_alias.c', 'local/function_name_alias.h',
           'callable_alias.c', 'local/callable_alias.h', 'grouped.c', 'local/grouped.h')
outputs = ('macros.o', 'variadic.o', 'paste.o', 'paste_chain.o', 'alias.o',
           'function_alias.o', 'function_name_alias.o', 'callable_alias.o', 'grouped.o', 'driver.o', 'app')
units = {s.encode() for s in sources if s.endswith('.c')}
with tempfile.TemporaryDirectory(prefix='cozaic-function-macro-') as tmp:
    for name, cc in (('candidate', cozaic), ('reference', gcc)):
        w = Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for rel in sources:
            shutil.copyfile(fixture/rel, w/rel)
        if capability_defs:
            cap_header = w/'local/function_alias.h'
            cap_header.write_bytes(capability_defs+b'#define ECHO'+cap_header.read_bytes().split(b'#define ECHO',1)[1])
        if dump_alias:
            name_header = w/'local/function_name_alias.h'
            name_header.write_bytes(dump_alias+b'#define INVOKE'+name_header.read_bytes().split(b'#define INVOKE',1)[1])
        if callable_defs:
            evp_header = w/'local/callable_alias.h'
            evp_header.write_bytes(callable_defs+b'#define CALL_TYPE'+
                                  evp_header.read_bytes().split(b'#define CALL_TYPE',1)[1])
        if grouped_defs:
            grouped_header = w/'local/grouped.h'
            grouped_header.write_bytes(grouped_defs+b'#define GROUP_VALUE'+
                                      grouped_header.read_bytes().split(b'#define GROUP_VALUE',1)[1])
        initial = (fixture/'local/range.h').read_text()
        revised = re.sub(r'^#define WIDTH\(from, to\).*$', line[0]+
                         '\n#define WIDTH(from, to) ISODCL((from),(to))',
                         initial, count=1, flags=re.M)
        assert revised != initial
        (w/'local/range.h').write_text(revised.replace('#define UPPER 6', f'#define UPPER {hi}'))
        text = (w/'macros.c').read_text().replace('APPLY(WIDTH,2,UPPER)', f'APPLY(WIDTH,{lo},UPPER)')
        (w/'macros.c').write_text(text)
        (w/'Makefile').write_text(makefile)
        (w/'driver.c').write_text(r'''#include <stdio.h>
int range_width(void), dropped(void);
unsigned variadic_value(void), paste_value(void), paste_chain_value(void);
int alias_value(void), alias_late_value(void), alias_call(void);
int function_alias_valid(int), function_alias_value(void), function_alias_empty(void);
void alias_name_argument(void), alias_name_body(void);
static int calls;
void seqbuf_dump(void) { calls += 7; }
void seqbuf_next(void) { calls += 11; }
int callable_alias_direct(int), callable_alias_body(int);
int grouped_signed(void), grouped_branch(void);
unsigned grouped_unsigned(void);
int EVP_MD_CTX_get0_md(int x) { return x+2; }
int EVP_MD_get_type(int x) { return x*3+1; }
int EVP_MD_get_block_size(int x) { return x*5+2; }
int main(void) {
    alias_name_argument();
    alias_name_body();
    printf("%d %d %u %u %u %d %d %d %d %d %d %d %d %d %d %d %u %d\n", range_width(), dropped(), variadic_value(),
           paste_value(), paste_chain_value(), alias_value(), alias_late_value(), alias_call(),
           function_alias_value(), function_alias_valid(40), function_alias_valid(41), function_alias_empty(), calls,
           callable_alias_direct(3), callable_alias_body(4),
           grouped_signed(), grouped_unsigned(), grouped_branch());
}
''')
        for file in (*sources, 'local/range.h', 'driver.c'):
            os.utime(w/file, (epoch, epoch))
        cmd = [make, '-rR', '--no-print-directory', 'app',
               'COMPILER='+shlex.join(cc), 'LINKER='+oracle]
        run(cmd, w)
        assert (w/'macros.d').read_bytes() == b'macros.o: macros.c local/range.h\n'
        assert (w/'variadic.d').read_bytes() == b'variadic.o: variadic.c local/variadic.h\n'
        assert (w/'paste.d').read_bytes() == b'paste.o: paste.c local/paste.h\n'
        assert (w/'paste_chain.d').read_bytes() == b'paste_chain.o: paste_chain.c local/paste_chain.h\n'
        assert (w/'alias.d').read_bytes() == b'alias.o: alias.c local/alias.h\n'
        assert (w/'function_alias.d').read_bytes() == b'function_alias.o: function_alias.c local/function_alias.h\n'
        assert (w/'function_name_alias.d').read_bytes() == b'function_name_alias.o: function_name_alias.c local/function_name_alias.h\n'
        assert (w/'callable_alias.d').read_bytes() == b'callable_alias.o: callable_alias.c local/callable_alias.h\n'
        assert (w/'grouped.d').read_bytes() == b'grouped.o: grouped.c local/grouped.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+1)} 7 35 71 155 41 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        run([*cmd, '-q'], w)
        for file in outputs:
            os.utime(w/file, (epoch+1, epoch+1))
        h = w/'local/range.h'
        h.write_text(h.read_text().replace(f'#define UPPER {hi}', f'#define UPPER {hi+4}'))
        os.utime(h, (epoch+2, epoch+2))
        run([*cmd, '-q'], w, status=1)
        assert {b'macros.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'macros.d').read_bytes() == b'macros.o: macros.c local/range.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 35 71 155 41 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+3, epoch+3))
        h = w/'local/variadic.h'
        h.write_text(h.read_text().replace('#define VA_BIAS 6u', '#define VA_BIAS 10u'))
        os.utime(h, (epoch+4, epoch+4))
        run([*cmd, '-q'], w, status=1)
        recipes = run([*cmd, '-n'], w).stdout
        assert {b'variadic.c'} == set(recipes.split()) & units, recipes
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'variadic.d').read_bytes() == b'variadic.o: variadic.c local/variadic.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 71 155 41 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+5, epoch+5))
        h = w/'local/paste.h'
        h.write_text(h.read_text().replace('#define PASTE_N4 9u', '#define PASTE_N4 13u'))
        os.utime(h, (epoch+6, epoch+6))
        run([*cmd, '-q'], w, status=1)
        recipes = run([*cmd, '-n'], w).stdout
        assert {b'paste.c'} == set(recipes.split()) & units, recipes
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'paste.d').read_bytes() == b'paste.o: paste.c local/paste.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 155 41 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+7, epoch+7))
        h = w/'local/paste_chain.h'
        h.write_text(h.read_text().replace('#define CHAIN_N23 9u', '#define CHAIN_N23 13u'))
        os.utime(h, (epoch+8, epoch+8))
        run([*cmd, '-q'], w, status=1)
        recipes = run([*cmd, '-n'], w).stdout
        assert {b'paste_chain.c'} == set(recipes.split()) & units, recipes
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'paste_chain.d').read_bytes() == b'paste_chain.o: paste_chain.c local/paste_chain.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 41 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+9, epoch+9))
        h = w/'local/alias.h'
        h.write_text(h.read_text().replace('#define STABILITY_TARGET 41','#define STABILITY_TARGET 42'))
        os.utime(h, (epoch+10, epoch+10))
        run([*cmd, '-q'], w, status=1)
        assert {b'alias.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns != (epoch+9)*10**9} == {'alias.o','app'}
        run([*cmd, '-q'], w)
        assert (w/'alias.d').read_bytes() == b'alias.o: alias.c local/alias.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 42 7 7 40 1 0 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+11, epoch+11))
        h = w/'local/function_alias.h'
        revised,n = re.subn(r'(?m)^(#define CAP_CHECKPOINT_RESTORE[ \t]+)40$',r'\g<1>41',h.read_text())
        assert n == 1, h
        h.write_text(revised)
        os.utime(h, (epoch+12, epoch+12))
        run([*cmd, '-q'], w, status=1)
        assert {b'function_alias.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns != (epoch+11)*10**9} == {'function_alias.o','app'}
        run([*cmd, '-q'], w)
        assert (w/'function_alias.d').read_bytes() == b'function_alias.o: function_alias.c local/function_alias.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 42 7 7 41 1 1 12 14 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+13, epoch+13))
        h = w/'local/function_name_alias.h'
        h.write_text(h.read_text().replace('seqbuf_dump', 'seqbuf_next'))
        os.utime(h, (epoch+14, epoch+14))
        run([*cmd, '-q'], w, status=1)
        assert {b'function_name_alias.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns != (epoch+13)*10**9} == {'function_name_alias.o','app'}
        run([*cmd, '-q'], w)
        assert (w/'function_name_alias.d').read_bytes() == b'function_name_alias.o: function_name_alias.c local/function_name_alias.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 42 7 7 41 1 1 12 22 16 19 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+15, epoch+15))
        h = w/'local/callable_alias.h'
        updated,n = re.subn(r'(?m)^(#define EVP_MD_CTX_type[ \t]+)EVP_MD_CTX_get_type$',
                            r'\g<1>EVP_MD_CTX_get_block_size',h.read_text())
        assert n == 1, h
        h.write_text(updated)
        os.utime(h, (epoch+16, epoch+16))
        run([*cmd, '-q'], w, status=1)
        assert {b'callable_alias.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns != (epoch+15)*10**9} == {'callable_alias.o','app'}
        run([*cmd, '-q'], w)
        assert (w/'callable_alias.d').read_bytes() == b'callable_alias.o: callable_alias.c local/callable_alias.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 42 7 7 41 1 1 12 22 27 32 2147483647 4294967295 4\n'.encode()
        for file in outputs:
            os.utime(w/file, (epoch+17, epoch+17))
        h = w/'local/grouped.h'
        updated,n = re.subn(r'(?m)^(#define INT32_MAX[ \t]+)\(0x7fffffff\)$',
                            r'\g<1>(0x7ffffffe)',h.read_text())
        assert n == 1, h
        h.write_text(updated)
        os.utime(h, (epoch+18, epoch+18))
        run([*cmd, '-q'], w, status=1)
        assert {b'grouped.c'} == set(run([*cmd, '-n'], w).stdout.split()) & units
        run(cmd, w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns != (epoch+17)*10**9} == {'grouped.o','app'}
        run([*cmd, '-q'], w)
        assert (w/'grouped.d').read_bytes() == b'grouped.o: grouped.c local/grouped.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39 79 159 42 7 7 41 1 1 12 22 27 32 2147483646 4294967295 8\n'.encode()

    w = Path(tmp)/'candidate'
    previous = [(w/n).read_bytes() for n in ('macros.o', 'macros.d')]
    for data, expected in (
        (b'#define F(x,...) (x)\nF(7)\n', b'C11 variadic macro requires an explicit variable argument'),
        (b'#define F(x,y,...) (x)\nF(7)\n', b'too few function macro arguments'),
        (b'#define F(x,...) x\n#define WRAP(...) F(__VA_ARGS__)\nWRAP(7)\n',
         b'C11 variadic macro requires an explicit variable argument'),
        (b'#define F(x,args...) x\n', b'GNU named variadic macro parameters'),
        (b'#define F(...,x) x\n', b"expected ')' after variadic macro ellipsis"),
        (b'#define F(...) __VA_OPT__(1)\n', b'__VA_OPT__ is unsupported in C11 mode'),
        (b'#define F(x) __VA_ARGS__\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define F(x,...) x , ## __VA_ARGS__\n', b'GNU comma-swallow token pasting'),
        (b'__VA_ARGS__\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#if defined(__VA_ARGS__)\n#endif\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#ifdef __VA_ARGS__\n#endif\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define DROP(...) 0\nDROP(__VA_ARGS__)\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define F(x) # not_a_parameter\n', b"macro '#' must precede a parameter"),
        (b'#define F(x) #\n', b"macro '#' must precede a parameter"),
        (b'#define F(x) ## x\n', b"macro '##' requires an operand"),
        (b'#define F(x) x %:%:\n', b"macro '##' requires an operand"),
        (b'#define F(x) x ## ## x\n', b"macro '##' requires an operand"),
        (b'#define F(x) x ## x ## x ## x\n', b'chain admits at most three operands'),
        (b'#define F(x) #x ## x\n', b"direct '#' and '##' composition"),
        (b'#define F(x) x ## %:x\n', b"direct '#' and '##' composition"),
        (b'#define F(x) '+b'x ## x '*9+b'\n', b'at most eight token paste groups'),
        (b'#define CAT(a,b) a ## b\nCAT(+,/)\n', b'macro token paste must form exactly one'),
        (b'#define CAT(a,b) a ## b\nCAT(/,*)\n', b'macro token paste must form exactly one'),
        (b'#define CAT(a,b) a ## b\nCAT(/,/)\n', b'macro token paste must form exactly one'),
        (b'#define CAT(a,b) a ## b\n#define OMIT(x) 7\n#define W(a,b) OMIT(a ## b)\nW(+,/)\n',
         b'macro token paste must form exactly one'),
        (b'#define C(a,b,c) a ## b ## c\nC(%:,%,:)\n', b'macro token paste must form exactly one'),
        (b'#define C(a,b,c) a ## b ## c\nC(a,b,+)\n', b'macro token paste must form exactly one'),
        (b'#define C(a,b,c) a ## b ## c\nC(__VA_,ARGS__,x)\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define C(a,b,c) a ## b ## c\nC(__VA_,OPT__,x)\n', b'__VA_OPT__ is unsupported in C11 mode'),
        (br'#define F(x) #x'+b'\n'+br'F(\n)'+b'\n', b'backslash outside a literal in a stringified argument is unsupported'),
        (b'#define F(x) #x\nint f(void){return F(alpha);}\n', b'character outside limited-C token grammar'),
        (b'#define F(x,x) x\n', b'duplicate function macro parameter'),
        (b'#define F(x,y) x\nF(1)\n', b'too few function macro arguments'),
        (b'#define F(x) x\nF(1,2)\n', b'too many function macro arguments'),
        (b'#define F() x\nF(1)\n', b'too many function macro arguments'),
        (b'#define F(x) x\nF(\n1)\n', b'unterminated function macro invocation on this line'),
        (b'#define F(x) x\nF /* comment\n*/ (1)\n', b'multiline function macro invocation'),
        (b'#define F(x) x\n#define A() F\nA()(1)\n', b'crossing a replacement boundary'),
        (b'#define F(x) x\n#if F(1)\n#endif\n', b'function macro calls in preprocessing conditions'),
        (b'#define F(x) x\n#define F(x) 1\n', b'conflicting macro definition'),
        (b'#define F(x) x\n'+b'F('*33+b'1'+b')'*33+b'\n', b'function macro expansion nesting exceeds 32'),
        (b'#define A defined\n', b'object alias to defined is unsupported'),
        (b'#define A B C\n', b'macro value must be a single integer or identifier token'),
        (b'#define A '+b'B'*64+b'\n', b'macro value must be a single integer or identifier token'),
        (b'#define B 1\n#define C 1\n#define A B\n#define A C\n', b'conflicting macro definition'),
        (b'#define F(x) x\n#define A F\n#if 1 || A\n#endif\n', b'object alias to a function macro is unsupported'),
        (b'#define ALIAS LOOP\n#define LOOP LOOP\n#define CAT(a,b) a##b\nCAT(AL,IAS)\n',
         b'cyclic object alias'),
        (b'#define A __LINE__\n#define ID(x) x\nID(A)\n', b'unbound reserved identifier'),
        (b'#define A _Pragma\n#define ID(x) x\nID(A)("STDC FENV_ACCESS ON")\n', b'unbound reserved identifier'),
        *((data, rejection) for data,_,rejection in rescan_alias_outside),
        *((b'#define GROUP '+value+b'\n', b'grouped object macro requires one parenthesized integer')
          for value in (b'(1*2)', b'(1U <<= 1)', b'((1))', b'(1UL)', b'(1.0)', b'(0x)',
                        b'(1,2)', b'(1) trailing', b'()', b'(2', b'(1 /* trivia */)',
                        b'(+1)', b'(--1)', b'(- -1)', b'(-1-2-3-4)', b'(-0x)', b'(-)',
                        b'(-1UL)', b'(-NAME)', b'(- /* trivia */ 1)', b'(-1- /* trivia */ 1)',
                        b'(-1*2)', b'(-1-defined)', b'(-1--2)', b'(-1-2L)', b'(-0xE-1)',
                        b'(-1-)', b'(-'+b'0'*25+b'-1)', b'(-1-'+b'0'*25+b')')),
        *((b'#define OP '+value+b'\n', b'operator macro requires one bounded')
          for value in (b'& &',b'&||',b'&&&',b'||=',b'~=',b'!= 1',b'^&',b'!a')),
        (b'#define OP +\n', b'macro value must be a single integer or identifier token'),
        (b'#define OP <<\n', b'macro value must be a single integer or identifier token'),
        (b'#define OP &\n#define OP &&\n', b'conflicting macro definition'),
        (b'#define OP ^=\n#if 1 OP 1\n#endif\n', b'unsupported conditional expression token'),
        (b'#define OP &=\n#define A OP\n#if 1 || (1 A 2)\n#endif\n', b'unsupported conditional expression token'),
        (b'#define OP |\n#if OP\n#endif\n', b'expected conditional operand'),
        (b'#define OP &\n#define RAW(a,b) a##b\n#define CAT(a,b) RAW(a,b)\nCAT(OP,|)\n',
         b'macro token paste must form exactly one'),
        (b'#define G (1)\n#define G ( 1 )\n', b'conflicting macro definition'),
        (b'#define G (01U)\n#define G (1U)\n', b'conflicting macro definition'),
        (b'#define G (1)\n#if G 2\n#endif\n', b'unexpected conditional expression token'),
        (b'#define G (09)\n#if 0 && G\n#endif\n', b'invalid conditional integer token'),
        (b'#define G (-09)\n#if 0 && G\n#endif\n', b'invalid conditional integer token'),
        (b'#define G (-1)\n#define G ( -1)\n', b'conflicting macro definition'),
        (b'#define G (-1)\n#define G (- 1)\n', b'conflicting macro definition'),
        (b'#define G (-1)\n#define G (1)\n', b'conflicting macro definition'),
        (b'#define G (-1)\n#if G 2\n#endif\n', b'unexpected conditional expression token'),
        (b'#define G (-1-2)\n#define G (-1 -2)\n', b'conflicting macro definition'),
        (b'#define G (-1-2)\n#define G (-1- 2)\n', b'conflicting macro definition'),
        (b'#define G (-1-2)\n#define G (-1-3)\n', b'conflicting macro definition'),
        (b'#define G (-1-2)\n#define G (-1-02)\n', b'conflicting macro definition'),
        (b'#define G (-1-2)\n#define G (-1)\n', b'conflicting macro definition'),
        (b'#define G (-09-1)\n#if 0 && G\n#endif\n', b'invalid conditional integer token'),
        (b'#define G (-1-09)\n#if 0 && G\n#endif\n', b'invalid conditional integer token'),
        (b'#define G (-1-09)\n#if (1 ? -1 : G) < 0\n#endif\n', b'invalid conditional integer token'),
        (b'#define G (-9223372036854775807-2)\n#if G\n#endif\n', b'signed integer overflow'),
        (b'#define G (-1-9223372036854775807)\n#if -G\n#endif\n', b'signed integer overflow'),
        (b'#define G (-1-18446744073709551616U)\n#if G\n#endif\n', b'conditional integer exceeds uintmax_t'),
        (b'#define G (-1-0x7fffffffffffffff)\nint f(void){return G;}\n',
         b'integer literal outside 32-bit subset'),
    ):
        (w/'macros.c').write_bytes(data)
        r = run(cozaic+['-c','macros.c','-MMD'], w, status=1, settings=clean)
        assert expected in r.stderr, (data, expected, r.stderr)
        assert [(w/n).read_bytes() for n in ('macros.o', 'macros.d')] == previous
    assert not list(w.rglob('.cozaic-*.tmp'))

# The actual macro-only eti.h is within the admitted grammar. Read it
# unchanged as a full quoted include and let its own .d edge drive Make.
with tempfile.TemporaryDirectory(prefix='cozaic-signed-group-') as tmp:
    for lane, cc in (('candidate',cozaic),('reference',gcc)):
        w = Path(tmp)/lane
        (w/'local').mkdir(parents=True)
        for path in ('signed_group.c','local/signed_group.h'):
            shutil.copyfile(fixture/path,w/path)
        grouped_header = w/'local/signed_group.h'
        edited_header = grouped_header
        deps = b'signed_group.o: signed_group.c local/signed_group.h'
        if a.reference_root:
            edited_header = w/'local/eti.h'
            shutil.copyfile(root/'usr/include/eti.h',edited_header)
            wrappers = grouped_header.read_bytes().split(b'#define NEGATIVE_ALIAS',1)[1]
            grouped_header.write_bytes(b'#include "eti.h"\n'+signed_err+signed_thread+
                                       b'#define NEGATIVE_ALIAS'+wrappers)
            deps += b' local/eti.h'
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        (w/'other.c').write_text('int unrelated(void) { return 6; }\n')
        (w/'driver.c').write_text(r"""#include <stdio.h>
int signed_group_err(void), signed_group_bad_argument(void), signed_group_case(void), unrelated(void);
unsigned signed_group_unsigned(void);
int main(void) {
    printf("%d %d %d %u %d\n", signed_group_err(), signed_group_bad_argument(),
           signed_group_case(), signed_group_unsigned(), unrelated());
}
""")
        (w/'Makefile').write_text("""app: signed_group.o other.o driver.o
	$(LINKER) -o $@ $^
signed_group.o: signed_group.c
	$(COMPILER) -c $< -MMD
other.o: other.c
	$(LINKER) -c $< -o $@
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include signed_group.d
""")
        cmd = [make,'-rR','--no-print-directory','app',
               'COMPILER='+shlex.join(cc),'LINKER='+oracle]
        run(cmd,w)
        assert (w/'signed_group.d').read_bytes()==deps+b'\n'
        assert run(['./app'],w).stdout==b'-1 -2 4 4294967295 6\n'
        run([*cmd,'-q'],w)
        produced = ('signed_group.o','other.o','driver.o','app')
        for file in produced:os.utime(w/file,(epoch+1,epoch+1))
        for file in ('other.c','driver.c'):os.utime(w/file,(epoch,epoch))
        updated,n = re.subn(rb'(?m)^(#define[ \t]+E_BAD_ARGUMENT[ \t]+)\(-2\)$',
                            rb'\g<1>(-3)',edited_header.read_bytes())
        assert n==1
        edited_header.write_bytes(updated)
        os.utime(edited_header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in produced if (w/file).stat().st_mtime_ns!= (epoch+1)*10**9}=={'signed_group.o','app'}
        assert (w/'signed_group.d').read_bytes()==deps+b'\n'
        assert run(['./app'],w).stdout==b'-1 -3 8 4294967295 6\n'
        run([*cmd,'-q'],w)

with tempfile.TemporaryDirectory(prefix='cozaic-minimum-group-') as tmp:
    for name, cc in (('candidate',cozaic),('reference',gcc)):
        w = Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for path in ('minimum_group.c','local/minimum_group.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void) { return 6; }\n')
        (w/'driver.c').write_text(r"""#include <stdio.h>
int minimum_group_value(void), minimum_group_edge(void), minimum_group_case(void), unrelated(void);
int main(void) {
    printf("%d %d %d %d\n", minimum_group_value(), minimum_group_edge(), minimum_group_case(), unrelated());
}
""")
        (w/'Makefile').write_text("""app: minimum_group.o driver.o other.o
	$(LINKER) -o $@ $^
minimum_group.o: minimum_group.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include minimum_group.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd = [make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps = b'minimum_group.o: minimum_group.c local/minimum_group.h\n'
        run(cmd,w)
        assert (w/'minimum_group.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'-2147483648 -15 4 6\n'
        run([*cmd,'-q'],w)
        outputs=('minimum_group.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/minimum_group.h'
        updated,n=re.subn(rb'(?m)^(#define INT32_MIN[ \t]+)\(-1-0x7fffffff\)$',
                          rb'\g<1>(-1-0x7ffffffe)',header.read_bytes())
        assert n==1
        header.write_bytes(updated)
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'minimum_group.o','app'}
        assert (w/'minimum_group.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'-2147483647 -15 8 6\n'
        run([*cmd,'-q'],w)

# A complete unedited standard header, not extracted definitions.
with tempfile.TemporaryDirectory(prefix='cozaic-iso646-') as tmp:
    for name, cc in (('candidate',cozaic),('reference',gcc)):
        w=Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for path in ('iso646.c','local/iso646.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void) { return 6; }\n')
        (w/'driver.c').write_text(r"""#include <stdio.h>
int iso646_bits(int, int), iso646_truth(int, int), iso646_branch(void), unrelated(void);
int main(void) {
    printf("%d %d %d %d %d %d\n", iso646_bits(7,2), iso646_truth(0,0),
           iso646_truth(0,1), iso646_truth(2,3), iso646_branch(), unrelated());
}
""")
        (w/'Makefile').write_text("""app: iso646.o driver.o other.o
	$(LINKER) -o $@ $^
iso646.o: iso646.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include iso646.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps=b'iso646.o: iso646.c local/iso646.h\n'
        run(cmd,w)
        assert (w/'iso646.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'20 1 0 1 7 6\n'
        run([*cmd,'-q'],w)
        outputs=('iso646.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/iso646.h'
        updated,count=re.subn(rb'(?m)^(#define xor_eq[ \t]+)\^=$',rb'\g<1>&=',header.read_bytes())
        assert count==1
        header.write_bytes(updated)
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'iso646.o','app'}
        assert (w/'iso646.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'23 1 0 1 7 6\n'
        run([*cmd,'-q'],w)

# One ordinary C integer atom: compare exact candidate ELF, then
# independently check both value and signedness against GCC.
octal_edges=(0,1,7,8,63,64,0x7ffffffe,0x7fffffff,0x80000000,0x80000001,0xfffffffe,0xffffffff)
octal_cases=[(n,s,i%5) for i,n in enumerate(octal_edges) for s in ('','u','U')]
octal_rng=random.Random(728928)
octal_cases.extend((octal_rng.randrange(1<<32),octal_rng.choice(('','u','U')),octal_rng.randrange(8))
                   for _ in range(128))
def literal_program(literals):
    text='unsigned literal_value(unsigned i) {\n'
    text+=''.join(f'    if(i=={i}u) return {lit};\n' for i,lit in enumerate(literals))
    text+='    return 0u;\n}\nint literal_signed(unsigned i) {\n'
    text+=''.join(f'    if(i=={i}u) return -1 < {lit};\n' for i,lit in enumerate(literals))
    return text+'    return 0;\n}\n'
with tempfile.TemporaryDirectory(prefix='cozaic-octal-literals-') as tmp:
    w=Path(tmp)
    octal=[f'0{"0"*z}{n:o}{suffix}' for n,suffix,z in octal_cases]
    hexa=[f'0x{n:x}{suffix}' for n,suffix,_ in octal_cases]
    (w/'base8.c').write_text(literal_program(octal))
    (w/'base16.c').write_text(literal_program(hexa))
    run(cozaic+['-c','base8.c','-MMD'],w,settings=clean)
    run(cozaic+['-c','base16.c'],w,settings=clean)
    run(gcc+['-c','base8.c','-o','reference.o'],w)
    assert (w/'base8.o').read_bytes()==(w/'base16.o').read_bytes()
    expected_values=','.join(f'{n}u' for n,_,_ in octal_cases)
    expected_signed=','.join(str(int(not suffix and n<=0x7fffffff)) for n,suffix,_ in octal_cases)
    (w/'driver.c').write_text(f"""unsigned literal_value(unsigned);
int literal_signed(unsigned);
int main(void) {{
    static const unsigned values[] = {{{expected_values}}};
    static const int signs[] = {{{expected_signed}}};
    for(unsigned i=0;i<{len(octal_cases)};i++)
        if(literal_value(i)!=values[i] || literal_signed(i)!=signs[i]) return 1;
    return 0;
}}
""")
    for name in ('base8','reference'):
        run([oracle,'driver.c',name+'.o','-o','verify'],w)
        run(['./verify'],w)
    (w/'wide_zero.c').write_text('unsigned many_zeros(void) { return 0'+'0'*32768+'777u; }\n')
    (w/'hex_short.c').write_text('unsigned many_zeros(void) { return 0x1ffu; }\n')
    for name in ('wide_zero','hex_short'):
        run(cozaic+['-c',name+'.c'],w,settings=clean)
    assert (w/'wide_zero.o').read_bytes()==(w/'hex_short.o').read_bytes()
    # Already-admitted driver syntax can now reach the ordinary C lexer
    # with the same octal spelling. Its flag and dependency rules stay fixed.
    (w/'flag.c').write_text('unsigned as_flag(void) {return FLAG;}\n')
    (w/'literal.c').write_text('unsigned as_flag(void) {return 0x1ffu;}\n')
    run(cozaic+['-c','-DFLAG=0777U','flag.c','-MMD'],w,settings=clean)
    run(cozaic+['-c','literal.c'],w,settings=clean)
    assert (w/'flag.d').read_bytes()==b'flag.o: flag.c\n'
    assert (w/'flag.o').read_bytes()==(w/'literal.o').read_bytes()
    kept=[(w/file).read_bytes() for file in ('base8.o','base8.d')]
    invalid_octal=('08','09U','000900U','0778','089u')
    wider_octal=('040000000000','040000000000l','040000000000ul','040000000000LL','040000000000ULL')
    for lit in (*invalid_octal,*wider_octal,'040000000000'+'7'*32768,'0x100000000'):
        (w/'base8.c').write_text(f'unsigned bad(void){{return {lit};}}\n')
        x=run(cozaic+['-c','base8.c','-MMD'],w,status=1,settings=clean)
        reason=b'invalid digit in octal integer literal' if lit in invalid_octal else b'integer literal outside 32-bit subset'
        assert reason in x.stderr,(lit[:100],x.stderr)
        assert kept==[(w/file).read_bytes() for file in ('base8.o','base8.d')]
        if lit in (*invalid_octal,*wider_octal):
            run(gcc+['-c','base8.c','-o','outside.o'],w,status=int(lit in invalid_octal))
    assert not list(w.rglob('.cozaic-*.tmp'))

# The full pinned architecture header is intentionally quoted, not a
# new system-include discovery route. The mixed executable uses its
# generated flags in the real local open/fcntl calls.
with tempfile.TemporaryDirectory(prefix='cozaic-fcntl-bits-') as tmp:
    for name,cc in (('candidate',cozaic),('reference',gcc)):
        w=Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for path in ('fcntl_bits.c','local/fcntl_bits.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void) {return 6;}\n')
        (w/'driver.c').write_text(r"""#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <unistd.h>
int fcntl_directory_flags(void), fcntl_getfd_request(void), fcntl_nonblocking(void);
int fcntl_directory_mode(unsigned), fcntl_literal_types(void), unrelated(void);
unsigned fcntl_uint_max(void);
int main(void) {
    int flags=fcntl_directory_flags();
    int fd=open(".",flags);
    if(fd<0) return 2;
    int state=fcntl(fd,fcntl_getfd_request());
    if(close(fd)!=0 || state<0) return 3;
    printf("%d %d %d %d %u %d %d\n",flags,!!(state&FD_CLOEXEC),fcntl_nonblocking(),
           fcntl_directory_mode(0040755),fcntl_uint_max(),fcntl_literal_types(),unrelated());
}
""")
        (w/'Makefile').write_text("""app: fcntl_bits.o driver.o other.o
	$(LINKER) -o $@ $^
fcntl_bits.o: fcntl_bits.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include fcntl_bits.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps=b'fcntl_bits.o: fcntl_bits.c local/fcntl_bits.h\n'
        run(cmd,w)
        assert (w/'fcntl_bits.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'589824 1 1 1 4294967295 1 6\n'
        run([*cmd,'-q'],w)
        outputs=('fcntl_bits.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/fcntl_bits.h'
        updated,count=re.subn(rb'(?m)^(#define O_CLOEXEC[ \t]+)02000000$',rb'\g<1>0',header.read_bytes())
        assert count==1
        header.write_bytes(updated)
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'fcntl_bits.o','app'}
        assert (w/'fcntl_bits.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'65536 0 1 1 4294967295 1 6\n'
        run([*cmd,'-q'],w)

# Use the existing production and pinned-header declarations exactly,
# without introducing a dependency on LP64 headers or system lookup.
scalar_header=(fixture/'local/scalar_types.h').read_bytes()
for rel,line in (
    ('toolchain/word.h',b'typedef unsigned int u32;'),
    ('cozaic/src/compiler.c',b'typedef unsigned U32;'),
    ('cozaic/src/compiler.c',b'typedef int I32;'),
):
    assert line in (fixture.parents[3]/rel).read_bytes().splitlines()
    assert line in scalar_header.splitlines()
if a.reference_root:
    source_lines=(root/'usr/include/bits/alltypes.h').read_bytes().splitlines()
    for line in scalar_header.splitlines()[-3:]:
        assert line in source_lines,line
    with tempfile.TemporaryDirectory(prefix='cozaic-typedef-gcc-headers-') as tmp:
        run(gcc+system+['-x','c','-c','-','-o',str(Path(tmp)/'types.o')],data=b"""#include <stdint.h>
#include <sys/types.h>
_Static_assert(_Generic((uint32_t)0,unsigned int:1,default:0),"uint32_t");
_Static_assert(_Generic((mode_t)0,unsigned int:1,default:0),"mode_t");
_Static_assert(_Generic((pid_t)0,int:1,default:0),"pid_t");
""")

scalar_bindings={
    b'u32':b'unsigned int',b'U32':b'unsigned int',b'I32':b'int',b'uint32_t':b'unsigned int',
    b'mode_t':b'unsigned int',b'pid_t':b'int',b'SignedWord':b'int',b'UnsignedWord':b'unsigned int',
    b'DecisionWord':b'unsigned int',
}
type_tokens=re.compile(rb'\bstruct UnsignedWord\b|\b('+b'|'.join(scalar_bindings)+rb')\b')
driver=r"""#include <stdio.h>
typedef struct TypedPair {int lo; unsigned hi;} TypedPair;
struct UnsignedWord {int lo; unsigned hi;};
int typedef_signed(int), typedef_local(int), typedef_loop(int), typedef_mode(unsigned), typedef_extern(unsigned);
unsigned typedef_unsigned(unsigned);
TypedPair typedef_pair(int, unsigned);
struct UnsignedWord typedef_tag(unsigned);
extern const int typedef_fixed;
extern unsigned typedef_mutable;
int unrelated(void);
int typedef_provider(unsigned x) {return x==4294967295u ? 9 : 0;}
int main(void) {
    TypedPair p=typedef_pair(-2,9);
    struct UnsignedWord t=typedef_tag(11);
    printf("%d %u %d %d %d %d %d %u %d %u %d %u %d\n",typedef_signed(-9),typedef_unsigned(4294967295u),
           typedef_local(-1),typedef_loop(3),typedef_mode(0040755),typedef_extern(4294967295u),
           p.lo,p.hi,t.lo,t.hi,typedef_fixed,typedef_mutable,unrelated());
}
"""
with tempfile.TemporaryDirectory(prefix='cozaic-scalar-typedef-') as tmp:
    for name,cc in (('candidate',cozaic),('reference',gcc)):
        w=Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for path in ('scalar_types.c','local/scalar_types.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void) {return 6;}\n')
        (w/'driver.c').write_text(driver)
        (w/'Makefile').write_text("""app: scalar_types.o driver.o other.o
	$(LINKER) -o $@ $^
scalar_types.o: scalar_types.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include scalar_types.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps=b'scalar_types.o: scalar_types.c local/scalar_types.h\n'
        run(cmd,w)
        assert (w/'scalar_types.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'-3 1431655765 0 18 1 10 -2 9 -7 11 -7 4294967295 6\n'
        run([*cmd,'-q'],w)
        if name=='candidate':
            pp=run(cozaic+['-E','-P','scalar_types.c'],w,settings=clean).stdout
            normalized=re.sub(rb'(?m)^typedef (?!struct )[^;\n]*[;]\n', b'', pp)
            normalized=type_tokens.sub(lambda m:scalar_bindings[m[1]] if m[1] else m[0],normalized)
            (w/'direct.c').write_bytes(normalized)
            run(cozaic+['-c','direct.c'],w,settings=clean)
            assert (w/'direct.o').read_bytes()==(w/'scalar_types.o').read_bytes()
        outputs=('scalar_types.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/scalar_types.h'
        updated,count=re.subn(rb'(?m)^typedef unsigned U32;$',b'typedef int U32;',header.read_bytes())
        assert count==1
        header.write_bytes(updated)
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'scalar_types.o','app'}
        assert (w/'scalar_types.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'-3 1431655765 1 18 1 10 -2 9 -7 11 -7 4294967295 6\n'
        run([*cmd,'-q'],w)

with tempfile.TemporaryDirectory(prefix='cozaic-typedef-boundary-') as tmp:
    w=Path(tmp)
    seed=(b'typedef int A0;\n'+b''.join(f'typedef A{i-1} A{i};\n'.encode() for i in range(1,48))+
          b'typedef int A47;\n'*64+b'int f(A47 x){return x;}\n' )
    use_future_name=b'int f(void){int Future=7;return Future;}\ntypedef int Future;\n'
    (w/'canonical.c').write_bytes(b'int f(int x){return x;}\n')
    (w/'t.c').write_bytes(seed)
    run(cozaic+['-c','t.c','-MMD'],w,settings=clean)
    run(cozaic+['-c','canonical.c'],w,settings=clean)
    assert (w/'t.o').read_bytes()==(w/'canonical.o').read_bytes()
    (w/'future.c').write_bytes(use_future_name)
    run(cozaic+['-c','future.c'],w,settings=clean)
    run(gcc+['-c','future.c','-o','future-ref.o'],w)
    kept=[(w/file).read_bytes() for file in ('t.o','t.d')]
    failures=[
        (seed+b'typedef int Overflow;\n',b'too many typedef names',0),
        (b'typedef int T;\ntypedef unsigned T;\nint f(void){return 0;}\n',b'conflicting typedef types',1),
        (b'int T=1;\ntypedef int T;\n',b'typedef conflicts with an ordinary declaration',1),
        (b'int T(void){return 1;}\ntypedef int T;\n',b'typedef conflicts with an ordinary declaration',1),
        (b'typedef int T;\nint T=1;\n',b'typedef conflicts with an ordinary declaration',1),
        (b'typedef int T;\nint T(void){return 1;}\n',b'invalid or conflicting function',1),
        (b'typedef int T;\ntypedef struct {int a,b;} T;\nint f(void){return 0;}\n',b'conflicting typedef types',1),
        (b'typedef struct {int a,b;} T;\ntypedef int T;\nint f(void){return 0;}\n',b'conflicting typedef types',1),
        (b'typedef int T;\nint f(void){int T=1;return T;}\n',b'cannot be shadowed',0),
        (b'typedef int T;\nint f(int T){return T;}\n',b'cannot be shadowed',0),
        (b'typedef int T;\nint f(int T);\nint g(void){return 0;}\n',b'cannot be shadowed',0),
        (b'int f(void){typedef int T;T a=1;return a;}\n',b'only file-scope typedef',0),
        (b'int f(void){Later x=1;return x;}\ntypedef int Later;\n',b'unknown variable',1),
        (b'int f(void){Later x={1,2};return x.a;}\ntypedef struct {int a,b;} Later;\n',b'unknown variable',1),
        (b'int f(void){struct Later x={1,2};return x.a;}\nstruct Later{int a,b;};\n',b'unknown pair struct tag',1),
        (b'typedef unsigned *T;\nint f(void){return 0;}\n',b'expected scalar typedef name',0),
        (b'typedef int T[3];\nint f(void){return 0;}\n',b'expected ; after scalar typedef',0),
        (b'typedef int A,B;\nint f(void){return 0;}\n',b'expected ; after scalar typedef',0),
        (b'typedef void T;\nint f(void){return 0;}\n',b'expected int, unsigned',0),
        (b'typedef char T;\nint f(void){return 0;}\n',b'plain char is outside',0),
        (b'typedef struct {int a,b;} A;\ntypedef A B;\nint f(void){return 0;}\n',b'requires an integer scalar type',0),
    ]
    for data,reason,ref_status in failures:
        (w/'t.c').write_bytes(data)
        failed=run(cozaic+['-c','t.c','-MMD'],w,status=1,settings=clean)
        assert reason in failed.stderr,(data,failed.stderr)
        assert kept==[(w/file).read_bytes() for file in ('t.o','t.d')]
        run(gcc+['-c','t.c','-o','reference.o'],w,status=ref_status)
    assert not list(w.rglob('.cozaic-*.tmp'))

# Differential C front-end test, not full compilation of the extracted headers.
if a.reference_root:
    header=(root/'usr/include/linux/typelimits.h').read_bytes()
    assert b'#define __KERNEL_INT_MAX ((int)(~0U >> 1))' in header.splitlines()
    with tempfile.TemporaryDirectory(prefix='cozaic-cast-gcc-header-') as tmp:
        w=Path(tmp)
        run(gcc+system+['-x','c','-c','-','-o',str(w/'reference.o')],data=b"""#include <linux/typelimits.h>
_Static_assert(__KERNEL_INT_MAX == 2147483647,"kernel int bound");
""")
        (w/'fragment.c').write_text('int bound(void){return ((int)(~0U >> 1));}\n')
        run(cozaic+['-c','fragment.c'],w,settings=clean)
        (w/'direct.c').write_text('int bound(void){return ((~0U >> 1));}\n')
        run(cozaic+['-c','direct.c'],w,settings=clean)
        assert (w/'fragment.o').read_bytes()==(w/'direct.o').read_bytes()

cast_src=(fixture/'cast_words.c').read_bytes()
for file, spelling in (
    ('ignore.h',b'return (int)an - (int)bn;'),
    ('wide.h',b'printed |= (int)(len & 1);'),
):
    assert spelling in (fixture.parents[3]/'you/src/rg'/file).read_bytes()
    assert spelling in cast_src
driver=(fixture.parent/'cast_driver.c').read_text()
# Erase only casts whose bits and consuming operations stay the same.
# Keep the signedness-sensitive comparisons and shifts as separate tests.
unchanged_rows={
    b'order',b'printed',b'constant',b'unary',b'nested',b'global',b'once',b'short',
    b'slot',b'member',b'config',
}
erased=re.sub(rb'(?m)^.*?\bcast_([a-z]+)\(.*?$',lambda m:
              re.sub(rb'\((?:int|unsigned int)\)',b'',m[0]) if m[1] in unchanged_rows else m[0],cast_src)
assert erased!=cast_src
with tempfile.TemporaryDirectory(prefix='cozaic-cast-words-') as tmp:
    for name,cc in (('candidate',cozaic),('reference',gcc)):
        w=Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for path in ('cast_words.c','local/cast_words.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void){return 6;}\n')
        (w/'driver.c').write_text(driver)
        (w/'Makefile').write_text("""app: cast_words.o driver.o other.o
	$(LINKER) -o $@ $^
cast_words.o: cast_words.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include cast_words.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps=b'cast_words.o: cast_words.c local/cast_words.h\n'
        run(cmd,w)
        assert (w/'cast_words.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'cast checks: 1\n'
        run([*cmd,'-q'],w)
        if name=='candidate':
            (w/'erased.c').write_bytes(erased)
            run(cozaic+['-c','erased.c'],w,settings=clean)
            assert (w/'cast_words.o').read_bytes()==(w/'erased.o').read_bytes()
        outputs=('cast_words.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/cast_words.h'
        header.write_text(header.read_text().replace('CAST_MASK 1','CAST_MASK 0'))
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'cast_words.o','app'}
        assert (w/'cast_words.d').read_bytes()==deps
        assert run(['./app','edited'],w).stdout==b'cast checks: 0\n'
        run([*cmd,'-q'],w)

with tempfile.TemporaryDirectory(prefix='cozaic-cast-boundary-') as tmp:
    w=Path(tmp)
    (w/'t.c').write_bytes(b'int f(int x){(x)=1;return (int)x;}\n')
    run(cozaic+['-c','t.c','-MMD'],w,settings=clean)
    kept=[(w/file).read_bytes() for file in ('t.o','t.d')]
    failures=[
        (b'int f(int x){((int)x)=1;return x;}',b'assignment needs a writable lvalue',1),
        (b'int f(int x){return ++(int)x;}',b'increment needs a writable scalar lvalue',1),
        (b'int f(int x){return ((int)x)++;}',b'increment needs a writable scalar lvalue',1),
        (b'int normal(int x){return x;}\nint f(int x){return (int)normal(x);}',b'no established 32-bit result',0),
        (b'int f(int x){return (int)(x=2);}',b'no established 32-bit result',0),
        (b'int f(int x){return (int)(x?1:2);}',b'no established 32-bit result',0),
        (b'int f(void){return (int){3};}',b'scalar compound literals are not supported',0),
        (b'int f(int x){return (int*)0!=0;}',b'expected ) after type',0),
        (b'int f(int x){(void)x;return 0;}',b'expected int, unsigned int, or declared type name',0),
        (b'struct P{int a,b;};\nint f(void){struct P p={1,2};return (int)p;}',b'cast requires an int or unsigned operand',1),
    ]
    for data,reason,ref_status in failures:
        (w/'t.c').write_bytes(data+b'\n')
        failed=run(cozaic+['-c','t.c','-MMD'],w,status=1,settings=clean)
        assert reason in failed.stderr,(data,failed.stderr)
        assert kept==[(w/file).read_bytes() for file in ('t.o','t.d')]
        run(gcc+['-c','t.c','-o','reference.o'],w,status=ref_status)
    assert not list(w.rglob('.cozaic-*.tmp'))

# Ordinary character words: exact source fragments, not entire product headers.
repo=fixture.parents[3]
ordinary=(fixture/'character_words.c').read_bytes()
for rel,spelling in (
    ('muk/src/bundle.h',rb"else if (c == 'b') c = '\b';"),
    ('muk/src/bundle.h',rb"else if (c == 'f') c = '\f';"),
    ('you/src/re/parse.h',rb"return '\f';"),
    ('you/src/re/parse.h',rb"return '\v';"),
):
    assert spelling in ordinary and spelling in (repo/rel).read_bytes()
simple_escapes=dict(zip(b"'\"?\\abfnrtv",(39,34,63,92,7,8,12,10,13,9,11)))
literal_token=re.compile(rb"'(?:\\(?:x[0-9a-fA-F]+|[0-7]{1,3}|['\"?\\abfnrtv])|[^'\\\r\n])'")
def byte_word(bits, initializer=False):
    if bits<128:return str(bits).encode()
    if initializer:return str(bits-256).encode()
    # Keep both the signed type and the low-word immediate in expression mode.
    return b'(int)0x%08xU'%(0xffffff00|bits)
def numeric_char(spelling, initializer=False):
    raw=spelling[1:-1]
    if raw.startswith(rb'\x'):bits=int(raw[2:],16)
    elif raw.startswith(b'\\'):
        bits=int(raw[1:],8) if raw[1] in b'01234567' else simple_escapes[raw[1]]
    else:bits=raw[0]
    return byte_word(bits,initializer)

# The replacement tag carries the byte, but the output and forwarding
# still observe the original literal spelling rather than its value.
same(rb"""#define BYTE '\377' /**/
#define BYTE '\377' /* same token */
#define ALIAS BYTE
#define CAP '\x000000000ff'
#if defined(ALIAS) && ALIAS < 0 && CAP == -1
negative
#endif
#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define PASTE(a,b) a##b
#define VAL 'q'
#define MAKE_VAL(tag) PASTE(tag,AL)
#define L 'l'
#define u8 'u'
RAW(ALIAS)
FORWARD(ALIAS)
PASTE(ALIAS,_tag)
MAKE_VAL(V)
L'a'
u8"kept"
#if L'\0' == 0
wide_unchanged
#endif
.BYTE.
#define ALT '\xff'
FORWARD(ALT)
#undef L
#define PREFIX(x) L x
PREFIX(ALIAS)
#undef BYTE
#define BYTE '\177'
#if ALIAS != 127
wrong_branch
#endif
ALIAS
""", [b'negative',b'"ALIAS"',rb""" "'\\377'" """.strip(),b'ALIAS_tag',b"'q'",b"L'a'",
      b'u8"kept"',b'wide_unchanged',b'.',rb"'\377'",b'.',rb""" "'\\xff'" """.strip(),
      b'L',rb"'\377'",rb"'\177'"])

if a.reference_root:
    def check_ftp_header():
        path='local/ftp.h'
        raw=(root/'usr/include/arpa/ftp.h').read_bytes()
        assert hashlib.sha256(raw).hexdigest()=='6424bd423562f20ff9c9fc4fe36b2e5aacf971149d73dbcf6ae3cb5bd51aa770'
        entries=dict(re.findall(rb'(?m)^#define[ \t]+([A-Z_]+)[ \t]+([^\n]+)$',raw))
        assert len(entries)==26
        chars={b'REC_ESC':-1,b'REC_EOR':1,b'REC_EOF':2}
        quoted=(fixture/'local/character_words.h').read_bytes()
        assert all(entries[n] in quoted and numeric_char(entries[n],True)==str(v).encode() for n,v in chars.items())
        values=[chars[n] if n in chars else int(text,0) for n,text in entries.items()]
        alias={b'REC_ESC':b'ESC_ALIAS',b'REC_EOR':b'KEEP(EOR_ALIAS)',b'REC_EOF':b'MAKE(REC_,EOF)'}
        include=(f'#include "{path}"\n'*2).encode()
        def selector(words):
            return (b'int ftp_flag(int i){\n'+b''.join(b'    if(i==%d)return %s;\n'%(i,w)
                    for i,w in enumerate(words))+b'    return -8;\n}\n')
        source=include+rb"""#define ESCAPE REC_ESC
#define ESC_ALIAS ESCAPE
#define EOR_ALIAS REC_EOR
#define KEEP(x) x
#define MAKE(a,b) a##b
#if ESC_ALIAS < 0 && EOR_ALIAS == 1 && REC_EOF == 2
#define FTP_SIGN 1
#else
#define FTP_SIGN 0
#endif
"""+selector([*(alias.get(n,n) for n in entries),b'FTP_SIGN'])
        expected=[*values,1]
        plain=selector(byte_word(v&255) if v<0 else str(v).encode() for v in expected)
        check_types=include+b''.join(
            b'_Static_assert(_Generic(%s,int:1,default:0) && %s==%d,"numeric flag");\n'%(n,n,v)
            for n,v in zip(entries,values))
        esc_index=list(entries).index(b'REC_ESC')
        driver=f"""int ftp_flag(int);
int main(int argc,char **argv){{
    (void)argv;
    static const int want[]={{{','.join(map(str,expected))}}};
    for(int i=0;i<{len(expected)};i++){{
        int value=argc==2 && i=={esc_index} ? 127 : argc==2 && i=={len(values)} ? 0 : want[i];
        if(ftp_flag(i)!=value)return 1;
    }}
    return ftp_flag(-1)!=-8 || ftp_flag({len(expected)})!=-8;
}}
"""
        before=rb"#define REC_ESC '\377'"
        assert raw.count(before)==1
        edited=raw.replace(before,rb"#define REC_ESC '\177'")
        if a.ftp_results:
            out=a.ftp_results.resolve()
            (out/'local').mkdir(parents=True,exist_ok=True)
            (out/path).write_bytes(raw)
            (out/'ftp-edited.h').write_bytes(edited)
            (out/'ftp-record.c').write_bytes(source)
            (out/'ftp-record-driver.c').write_text(driver)
        with tempfile.TemporaryDirectory(prefix='cozaic-ftp-record-') as tmp:
            for lane,compiler in (('candidate',cozaic),('reference',gcc)):
                w=Path(tmp)/lane
                (w/'local').mkdir(parents=True)
                (w/path).write_bytes(raw)
                (w/'ftp-record.c').write_bytes(source)
                (w/'driver.c').write_text(driver)
                (w/'Makefile').write_text("""app: ftp-record.o driver.o
	$(LINKER) -o $@ $^
ftp-record.o: ftp-record.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include ftp-record.d
""")
                for f in w.rglob('*'):
                    if f.is_file():os.utime(f,(epoch,epoch))
                cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(compiler),'LINKER='+oracle]
                args=['-c','ftp-record.c','-MMD']
                deps=b'ftp-record.o: ftp-record.c local/ftp.h\n'
                run(cmd,w)
                run(['./app'],w)
                run([*cmd,'-q'],w)
                obj=(w/'ftp-record.o').read_bytes()
                assert (w/'ftp-record.d').read_bytes()==deps
                if lane=='candidate':
                    (w/'typed.c').write_bytes(check_types)
                    run(gcc+['-c','typed.c'],w)
                    pp=['-E','-P','ftp-record.c']
                    left=run(cozaic+pp,w,settings=clean).stdout
                    assert token.findall(left)==token.findall(run(gcc+pp,w).stdout)
                    assert rb"'\377'" in left and b'ESC_ALIAS' not in left
                    (w/'numeric.c').write_bytes(plain)
                    for cc in [cozaic]+([[str(a.baseline.resolve())]] if a.baseline else []):
                        run(cc+['-c','numeric.c'],w,settings=clean)
                        assert (w/'numeric.o').read_bytes()==obj
                    assert b'There are no relocations' in run(['readelf','-Wr','ftp-record.o'],w).stdout
                    failed=run(cozaic+['-DFTP_NAMES',*args],w,status=1,settings=clean)
                    # Exact pre-literal evidence is kept separately:
                    # lexing reached the first quote at :30:23. New tokens
                    # do not admit the optional plain-char array type.
                    assert failed.stderr==b'local/ftp.h:30:1: error: plain char is outside the admitted scalar types\n'
                    assert [(w/f).read_bytes() for f in ('ftp-record.o','ftp-record.d')]==[obj,deps]
                    if a.ftp_results:
                        (out/'ftp-record.o').write_bytes(obj)
                outputs=('app','ftp-record.o','driver.o')
                for f in outputs:os.utime(w/f,(epoch+1,epoch+1))
                header=w/path
                header.write_bytes(edited)
                os.utime(header,(epoch+2,epoch+2))
                run([*cmd,'-q'],w,status=1)
                run(cmd,w)
                assert {f for f in outputs if (w/f).stat().st_mtime_ns!=(epoch+1)*10**9}=={'app','ftp-record.o'}
                changed=(w/'ftp-record.o').read_bytes()
                assert changed!=obj and (w/'ftp-record.d').read_bytes()==deps
                run(['./app','edited'],w)
                run([*cmd,'-q'],w)
                if lane=='candidate' and a.ftp_results:
                    (out/'ftp-edited.o').write_bytes(changed)

    check_ftp_header()

# The same bounded scanner covers every printable byte (except the
# excluded quote/escape) with no archive-specific spelling or lookup.
plain_strings=[b'""',b'"0123456789012"',b'"/* // */"']
plain_strings += [b'"'+bytes([b])+b'"' for b in range(32,127) if b not in (34,92)]
same(b''.join(b'#define S%d %s/* kept */\n'%(i,s) for i,s in enumerate(plain_strings))+
     b' '.join(b'S%d'%i for i in range(len(plain_strings)))+b'\n',plain_strings)
same(rb'''#define L "wide"
#define A L
#define RAW(x) #x
#define FWD(x) RAW(x)
#define CAT(a,b) a##b
#define WIDE(x) CAT(L,x)
L"raw" L "raw" A "" FWD(L"raw") WIDE(A)
''',[b'L"raw"',b'"wide"',b'"raw"',b'"wide"',b'""',rb'"L\"raw\""',b'L"wide"'])
same(b'#define S "kept" // note\n#define S "kept"/**/\nS\n', [b'"kept"'])
same(b'#define S "disabled"\n#if 0\n#if S\n#endif\n#endif\nS\n',[b'"disabled"'])

same(rb"""#define A S
#define ID(x) x
#define S "first"
ID(A)
#undef S
#define S '\377'
#if A < 0
ID(A)
#endif
#undef S
#define S "last"
A
""",[b'"first"',rb"'\377'",b'"last"'])

with tempfile.TemporaryDirectory(prefix='cozaic-string-macro-errors-') as tmp:
    w=Path(tmp)
    (w/'test.c').write_bytes(b'int f(void){return 42;}\n')
    run(cozaic+['-c','test.c','-MMD'],w)
    kept=[(w/f).read_bytes() for f in ('test.o','test.d')]
    failures=[
        (b'#define S "missing\n',1,11,b'string macro requires one unescaped ASCII literal'),
        (b'#define S "01234567890123"\n',1,11,b'string macro requires one unescaped ASCII literal'),
        (rb'#define S "a\n"'+b'\n',1,11,b'string macro requires one unescaped ASCII literal'),
        (b'#define S "\t"\n',1,11,b'string macro requires one unescaped ASCII literal'),
        (b'#define S "x" "y"\n',1,15,b'string macro permits only trivia'),
        (b'#define S "x"/* across\n*/\n',1,14,b'string macro permits only trivia'),
        (b'#define S L"x"\n',1,11,b'macro value must be a single integer or identifier token'),
        (b'#define S "new"\n#define S "old"\n',2,9,b'conflicting macro definition'),
        (b'#define S "bad"\n#if S\n#endif\n',2,5,b'string literals are not allowed in preprocessing conditions'),
        (b'#define S "bad"\n#if 0\n#elif S\n#endif\n',3,7,b'string literals are not allowed in preprocessing conditions'),
        (b'#define S "bad"\n#define A S\n#if 1 || A\n#endif\n',3,10,b'string literals are not allowed in preprocessing conditions'),
        (b'#define S "code"\nint f(void){return S[0];}\n',2,20,b'character outside limited-C token grammar'),
    ]
    for source,line,column,message in failures:
        (w/'test.c').write_bytes(source)
        result=run(cozaic+['-c','test.c','-MMD'],w,status=1,settings=clean)
        assert f'test.c:{line}:{column}: error: '.encode()+message in result.stderr,(source,result.stderr)
        assert not result.stdout and kept==[(w/f).read_bytes() for f in ('test.o','test.d')]
    command_line=run(cozaic+['-DS="quote"','-E','-P','test.c'],w,status=1,settings=clean)
    assert b'invalid command-line integer macro' in command_line.stderr and not command_line.stdout

if a.reference_root:
    raw=(root/'usr/include/cpio.h').read_bytes()
    assert hashlib.sha256(raw).hexdigest()=='fd1fdd0848156a84d2af916be5069cc688117b38f4d44012e19f02bd14b6a8a9'
    assert raw.count(b'"070707"')==1
    edited=raw.replace(b'"070707"',b'"070708"')
    names=('IRUSR IWUSR IXUSR IRGRP IWGRP IXGRP IROTH IWOTH IXOTH ISUID ISGID ISVTX '
           'ISBLK ISCHR ISDIR ISFIFO ISSOCK ISLNK ISCTG ISREG').split()
    values=('0400 0200 0100 040 020 010 04 02 01 04000 02000 01000 '
            '060000 020000 040000 010000 0140000 0120000 0110000 0100000').split()
    def select_cpio(items):
        return (b'unsigned cpio_flag(int n){\n'+b''.join(b'if(n==%d)return %s;\n'%(i,value.encode())
               for i,value in enumerate(items))+b'return 0u;\n}\n')
    source=b'#include "local/cpio.h"\n'+select_cpio(['C_'+n for n in names])
    spelling=b'''#include "local/cpio.h"
#define MAGIC_ALIAS MAGIC
#define RAW(x) #x
#define FORWARD(x) RAW(x)
#define CAT(a,b) a##b
#define MAGIC_tag 7
#if !defined(MAGIC_ALIAS) || !defined(MAGIC)
#error expected both definitions
#endif
const char *const magic_words[]={
    MAGIC, MAGIC_ALIAS, RAW(MAGIC), RAW(MAGIC_ALIAS), FORWARD(MAGIC), FORWARD(MAGIC_ALIAS)
};
int cpio_paste(void){return CAT(MAGIC,_tag);}
'''
    driver=r'''#include <string.h>
extern const char *const magic_words[];
unsigned cpio_flag(int);
int cpio_paste(void);
int main(int argc,char **argv){
    (void)argv;
    static const unsigned mode[]={VALUES};
    const char *magic=argc==2?"070708":"070707";
    const char *quoted=argc==2?"\"070708\"":"\"070707\"";
    const char *want[]={magic,magic,"MAGIC","MAGIC_ALIAS",quoted,quoted};
    for(int i=0;i<20;i++)if(cpio_flag(i)!=mode[i])return 1;
    for(int i=0;i<6;i++)if(strcmp(magic_words[i],want[i]))return 2;
    return cpio_paste()!=7 || cpio_flag(-1)!=0 || cpio_flag(20)!=0;
}
'''.replace('VALUES',','.join(values))
    if a.cpio_results:
        out=a.cpio_results.resolve()
        (out/'local').mkdir(parents=True,exist_ok=True)
        for rel,data in (('local/cpio.h',raw),('cpio-edited.h',edited),('cpio-modes.c',source),
                         ('cpio-spelling.c',spelling),('cpio-driver.c',driver.encode())):
            (out/rel).write_bytes(data)
    with tempfile.TemporaryDirectory(prefix='cozaic-pinned-cpio-') as tmp:
        expanded={}
        for lane,compiler in (('reference',gcc),('cozaic',cozaic)):
            w=Path(tmp)/lane
            (w/'local').mkdir(parents=True)
            header=w/'local/cpio.h'
            (w/'cpio-modes.c').write_bytes(source)
            (w/'cpio-spelling.c').write_bytes(spelling)
            (w/'cpio-driver.c').write_text(driver)
            header.write_bytes(raw)
            (w/'Makefile').write_text('''app: cpio-modes.o cpio-spelling.o cpio-driver.o
	$(LINKER) -o $@ $^
cpio-modes.o: cpio-modes.c
	$(COMPILER) -c $< -MMD
cpio-spelling.i: cpio-spelling.c local/cpio.h
	$(COMPILER) -E -P $< > $@
cpio-spelling.o: cpio-spelling.i
	$(LINKER) -x cpp-output -c $< -o $@
cpio-driver.o: cpio-driver.c
	$(LINKER) -c $< -o $@
-include cpio-modes.d
''')
            for f in w.rglob('*'):
                if f.is_file():os.utime(f,(epoch,epoch))
            cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(compiler),'LINKER='+oracle]
            dep=b'cpio-modes.o: cpio-modes.c local/cpio.h\n'
            run(cmd,w)
            run(['./app'],w)
            run([*cmd,'-q'],w)
            obj=(w/'cpio-modes.o').read_bytes()
            initial=(w/'cpio-spelling.i').read_bytes()
            assert (w/'cpio-modes.d').read_bytes()==dep
            outputs=('cpio-modes.o','cpio-spelling.o','cpio-spelling.i','cpio-driver.o','app')
            for f in outputs:os.utime(w/f,(epoch+1,epoch+1))
            header.write_bytes(edited);os.utime(header,(epoch+2,epoch+2))
            run([*cmd,'-q'],w,status=1)
            run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
            assert {f for f in outputs if (w/f).stat().st_mtime_ns!=(epoch+1)*10**9}==set(outputs)-{'cpio-driver.o'}
            after=(w/'cpio-spelling.i').read_bytes()
            assert after!=initial and (w/'cpio-modes.o').read_bytes()==obj
            assert (w/'cpio-modes.d').read_bytes()==dep
            expanded[lane]=(initial,after)
            if lane=='cozaic':
                (w/'numeric.c').write_bytes(select_cpio(values))
                for cc in [cozaic]+([baseline] if baseline else []):
                    run(cc+['-c','numeric.c'],w,settings=clean)
                    assert (w/'numeric.o').read_bytes()==obj
                if a.cpio_results:
                    for name,data in (('cpio-modes.o',obj),('cpio-raw.i',initial),('cpio-edited.i',after)):
                        (out/name).write_bytes(data)
        assert tuple(map(token.findall,expanded['cozaic']))==tuple(map(token.findall,expanded['reference']))
    print('PASS pinned complete cpio.h: 20 mode constants, raw/forwarded spelling, and MAGIC-only Make rebuild')

with tempfile.TemporaryDirectory(prefix='cozaic-character-macro-') as tmp:
    w=Path(tmp)
    root_source=b'#include "char.h"\nint f(void){return CHAR_VALUE;}\n'
    (w/'t.c').write_bytes(root_source)
    (w/'char.h').write_bytes(rb"#define CHAR_VALUE '\377'"+b'\n')
    run(cozaic+['-c','t.c','-MMD'],w,settings=clean)
    kept=[(w/f).read_bytes() for f in ('t.o','t.d')]
    reason=b'character macro requires one supported unprefixed byte literal'
    failures=(
        (rb"#define CHAR_VALUE '\x100'",reason,1),
        (rb"#define CHAR_VALUE '\8'",reason,1),
        (b"#define CHAR_VALUE ''",reason,1),
        (b"#define CHAR_VALUE 'ab'",reason,0),
        (rb"#define CHAR_VALUE '\x0000000000ff'",reason,0),
        (b"#define CHAR_VALUE 'x'/**/5",b'char.h:1:27: error: character macro permits only trivia',1),
        (rb"#define CHAR_VALUE '\377'"+b'\n'+rb"#define CHAR_VALUE '\xff'",b'conflicting macro definition',1),
        (b"#define CHAR_VALUE L'x'",b'macro value must be a single integer or identifier token',0),
    )
    for text,message,status in failures:
        (w/'char.h').write_bytes(text+b'\n')
        bad=run(cozaic+['-c','t.c','-MMD'],w,status=1,settings=clean)
        assert message in bad.stderr,(text,message,bad.stderr)
        assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
        run(gcc+['-c','t.c','-o','reference.o'],w,status=status)
    (w/'char.h').write_text("#define CHAR_VALUE 'r'\n#define ALIAS CHAR_VALUE\n")
    (w/'t.c').write_text('#include "char.h"\nint f(ALIAS x){return 0;}\n')
    bad=run(cozaic+['-c','t.c','-MMD'],w,status=1,settings=clean)
    assert b't.c:2:7: error: expected int, unsigned int' in bad.stderr,bad.stderr
    bad=run(cozaic+["-DCHAR_VALUE='x'",'-c','t.c','-MMD'],w,status=1,settings=clean)
    assert b'invalid command-line integer macro' in bad.stderr
    assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
    assert not list(w.rglob('.cozaic-*.tmp'))

driver=(fixture.parent/'character_words_driver.c').read_text()
with tempfile.TemporaryDirectory(prefix='cozaic-ordinary-character-') as tmp:
    for lane,cc in (('candidate',cozaic),('reference',gcc)):
        w=Path(tmp)/lane
        (w/'local').mkdir(parents=True)
        for path in ('character_words.c','local/character_words.h'):
            shutil.copyfile(fixture/path,w/path)
        (w/'other.c').write_text('int unrelated(void){return 6;}\n')
        (w/'driver.c').write_text(driver)
        (w/'Makefile').write_text("""app: character_words.o driver.o other.o
	$(LINKER) -o $@ $^
character_words.o: character_words.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include character_words.d
""")
        for path in w.rglob('*'):
            if path.is_file():os.utime(path,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(cc),'LINKER='+oracle]
        deps=b'character_words.o: character_words.c local/character_words.h\n'
        run(cmd,w)
        assert (w/'character_words.d').read_bytes()==deps
        assert run(['./app'],w).stdout==b'record escape: -1\n'
        run([*cmd,'-q'],w)
        if lane=='candidate':
            pp=run(cozaic+['-E','-P','character_words.c'],w,settings=clean).stdout
            canon=b''.join(literal_token.sub(lambda m:numeric_char(m[0],line.startswith(b'const int ')),line)
                           for line in pp.splitlines(keepends=True))
            assert canon!=pp and b"'" not in canon
            (w/'numeric.c').write_bytes(canon)
            run(cozaic+['-c','numeric.c'],w,settings=clean)
            assert (w/'character_words.o').read_bytes()==(w/'numeric.o').read_bytes()
        outputs=('character_words.o','driver.o','other.o','app')
        for file in outputs:os.utime(w/file,(epoch+1,epoch+1))
        header=w/'local/character_words.h'
        header.write_bytes(header.read_bytes().replace(rb"'\377'",rb"'\177'"))
        os.utime(header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,status=1)
        run(cmd,w)
        assert {file for file in outputs if (w/file).stat().st_mtime_ns!=(epoch+1)*10**9}=={'character_words.o','app'}
        assert (w/'character_words.d').read_bytes()==deps
        assert run(['./app','edited'],w).stdout==b'record escape: 127\n'
        run([*cmd,'-q'],w)

ordinary_bytes=(
    [(b"'\\x%02x'"%n,n) for n in range(256)]+[(b"'\\%03o'"%n,n) for n in range(256)]+
    [(b"'"+bytes([c])+b"'",c) for c in range(32,127) if c not in (39,92)]+
    [(b"'\\%c'"%k,v) for k,v in simple_escapes.items()]
)
assert len(ordinary_bytes)==616
old_controls=[(b"'%c'"%c,c) for c in (1,7,8,9,11,12,127)]
long_unit=b"'\\x"+b'0'*32768+b"ff'"
with tempfile.TemporaryDirectory(prefix='cozaic-ordinary-character-matrix-') as tmp:
    w=Path(tmp)
    cases=[*ordinary_bytes,*old_controls,(long_unit,255)]
    def matrix(rows):
        return (b'int byte_matrix(void){\n'+b''.join(b'if (%s != %s) return %d;\n'%(left,byte_word(bits),i+1)
                  for i,(left,bits) in enumerate(rows))+b'return 0;\n}\n')
    (w/'byte.c').write_bytes(matrix(cases))
    (w/'numeric.c').write_bytes(matrix((byte_word(bits),bits) for _,bits in cases))
    (w/'verify.c').write_bytes(b'int byte_matrix(void); int main(void){return byte_matrix()!=0;}\n')
    run(cozaic+['-c','byte.c','-MMD'],w,settings=clean)
    run(cozaic+['-c','numeric.c'],w,settings=clean)
    assert (w/'byte.o').read_bytes()==(w/'numeric.o').read_bytes()
    run(gcc+['-c','byte.c','-o','reference.o'],w)
    for obj in ('byte.o','reference.o'):
        run([oracle,'verify.c',obj,'-o','app'],w)
        run(['./app'],w)

    kept=[(w/file).read_bytes() for file in ('byte.o','byte.d')]
    failures=[
        (rb"'\x100'",b'character escape exceeds one byte',1),
        (rb"'\400'",b'character escape exceeds one byte',1),
        (rb"'\x'",b'hexadecimal character escape requires a digit',1),
        (rb"'\8'",b'unsupported character escape',1),
        (rb"''",b'invalid unescaped character',1),
        (rb"'ab'",b'expected one ASCII character',0),
        (rb"'\0000'",b'expected one ASCII character',0),
        (rb"L'\0'",b'unknown variable',0),
        (rb"u'\0'",b'unknown variable',0),
        (rb"U'\0'",b'unknown variable',0),
        (rb"'\u00a0'",b'unsupported character escape',0),
        (long_unit[:3]+b'1'+long_unit[4:],b'character escape exceeds one byte',1),
    ]
    for spelling,reason,ref_status in failures:
        (w/'byte.c').write_bytes(b'int byte_matrix(void){return '+spelling+b';}\n')
        failed=run(cozaic+['-c','byte.c','-MMD'],w,status=1,settings=clean)
        assert reason in failed.stderr,(spelling[:100],failed.stderr)
        assert kept==[(w/file).read_bytes() for file in ('byte.o','byte.d')]
        run(gcc+['-c','byte.c','-o','reference.o'],w,status=ref_status)
    assert not list(w.rglob('.cozaic-*.tmp'))

# A closed numeric tail does not change the replacement, its type, or
# inactive branches, including when the comment closes on a later line.
max_numeric_token=b'00000000000052U'
assert len(max_numeric_token)==15
numeric_tail_program=b"""#define VALUE 0x2au/**/ /* #endif */ // ignored
#define VALUE 0x2au /* different description */
#define OCTAL 052/* one comment * /
and it closes here */
#define BOUND """+max_numeric_token+b"""/* boundary before this comment */
#if 0
#define VALUE 2u /**/ unsupported extra tokens which stay inactive
#endif
#if VALUE == OCTAL && VALUE == 42 && BOUND == 42
unsigned selected(void){return BOUND;}
#else
unsigned selected(void){return 1u;}
#endif
"""
same(numeric_tail_program)
same(b'#define N 1 /* a\\\nb */\nN\n')
with tempfile.TemporaryDirectory(prefix='cozaic-closed-numeric-tail-') as tmp:
    w=Path(tmp)
    (w/'t.c').write_bytes(numeric_tail_program)
    (w/'literal.c').write_text('unsigned selected(void){return 42u;}\n')
    run(cozaic+['-c','t.c','-MMD'],w,settings=clean)
    run(cozaic+['-c','literal.c'],w,settings=clean)
    kept=[(w/f).read_bytes() for f in ('t.o','t.d')]
    assert kept[0]==(w/'literal.o').read_bytes()
    if baseline:
        run(baseline+['-c','t.c','-MMD'],w,settings=clean)
        assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
        assert run(baseline+['-E','-P','t.c'],w,settings=clean).stdout==run(cozaic+['-E','-P','t.c'],w,settings=clean).stdout
    failures=[
        (b'#define N 1/* old */\n#define N 01/**/\n',b'conflicting macro definition',1),
        (b'#define N 1/**/u\n',b'macro value must be a single integer or identifier token',0),
        (b'#define N 1/*/\n',b'macro value must be a single integer or identifier token',1),
        (b'#define N /* prefix */ 1\n',b'macro value must be a single integer or identifier token',0),
        (b'#define N /**/\n',b'macro value must be a single integer or identifier token',0),
        (b'#define N OTHER /**/\n',b'macro value must be a single integer or identifier token',0),
        (b'#define N (1) /**/\n',b'grouped object macro requires one parenthesized integer',0),
        (b'#define N & /**/\n',b'operator macro requires one bounded',0),
    ]
    failures += [(b'#define N '+v+b' /* case */\n',b't.c:1:11: error: macro value must be a single integer',0)
                 for v in (b'0'+max_numeric_token,max_numeric_token+b'x',max_numeric_token+b'.0',
                           b'0x',b'0xEUfoo',b'0xE+1',b'0xE-1')]
    for source,reason,ref_status in failures:
        (w/'t.c').write_bytes(source+b'unsigned selected(void){return 42u;}\n')
        result=run(cozaic+['-c','t.c','-MMD'],w,status=1,settings=clean)
        assert reason in result.stderr and not result.stdout,(source,result.stderr)
        assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
        if baseline:
            pred=run(baseline+['-c','t.c','-MMD'],w,status=1,settings=clean)
            assert (pred.stdout,pred.stderr)==(result.stdout,result.stderr)
            assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
        run(gcc+flags,data=source,status=ref_status)
    (w/'t.c').write_text('unsigned selected(void){return 42u;}\n')
    result=run(cozaic+['-DN=1 /* command line */','-c','t.c','-MMD'],w,status=1,settings=clean)
    assert b'invalid command-line integer macro' in result.stderr
    assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
    assert not list(w.rglob('.cozaic-*.tmp'))

# Exercise an actual Make PP pipeline without presuming Cozaic can
# lower C string values. The linked values use the external C compiler.
with tempfile.TemporaryDirectory(prefix='cozaic-stringification-') as tmp:
    for name, cc in (('candidate', cozaic), ('reference', gcc)):
        w = Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for rel in ('stringify.c', 'local/stringify.h'):
            shutil.copyfile(fixture/rel, w/rel)
            os.utime(w/rel, (epoch, epoch))
        (w/'Makefile').write_text('''labels: labels.i verify.c
	$(LINKER) -o $@ -x cpp-output $< -x c verify.c
labels.i: stringify.c local/stringify.h
	$(COMPILER) -E -P $< > $@
''')
        (w/'verify.c').write_text('''#include <stdio.h>
extern const char *const labels[];
int main(void) { puts(labels[0]); puts(labels[1]); }
''')
        os.utime(w/'verify.c', (epoch, epoch))
        cmd = [make, '-rR', '--no-print-directory', 'labels',
               'COMPILER='+shlex.join(cc), 'LINKER='+oracle]
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert run(['./labels'], w).stdout == b'LABEL_NUMBER\n7u\n'
        for file in ('labels.i', 'labels'):
            os.utime(w/file, (epoch+1, epoch+1))
        header = w/'local/stringify.h'
        header.write_text(header.read_text().replace('LABEL_NUMBER 7u','LABEL_NUMBER 9u'))
        os.utime(header, (epoch+2, epoch+2))
        run([*cmd, '-q'], w, status=1)
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert run(['./labels'], w).stdout == b'LABEL_NUMBER\n9u\n'

print(f'PASS: GCC {version} C11 tokens, 192 fixed/128 variadic/192 quoted/192 pair/192 chain seeded probes; '
      f'Make rebuilds ISODCL {2*(hi-lo+1)}→{2*(hi-lo+5)}, variadic 35→39, spelling 7u→9u, '
      'pasting 71→79, chains 155→159 and aliases 41→42; '
      '192 seeded alias starts, 128-slot cycle and pinned libevent/musl/lzma predicates; '
      'scalar/name/callable aliases, stdint groups and full eti.h signed groups with exact Make edits; '
      f'32 difference shapes, {len(matrix_want)} typed differences; '
      f'complete iso646.h, {seam_cases} minimal operator seams; '
      f'{len(octal_cases)} C octal/hex ELF and GCC type cases, full fcntl bits and actual open/fcntl; '
      'scalar typedef substitution, Make-only local typing change, namespace and source-order boundaries; '
      'scalar word casts, cast-neutral ELF, Make edit, rvalue and fail-closed boundaries; '
      'ordinary character words, 616 spellings, numeric ELF and strict GCC/Make; '
      'numeric defines keep exact redefinition/branch semantics with closed tails; rejection preserves outputs')
