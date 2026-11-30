#!/usr/bin/env python3
"""Compare real C11 preprocessing, Make rebuilds, and fail-closed macros."""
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
p.add_argument('--reference-root', type=Path)
p.add_argument('--header', type=Path, default=Path('/usr/include/linux/iso_fs.h'))
a = p.parse_args()
cozaic = [str(a.compiler.resolve())]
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

def same(data):
    got = run(cozaic+flags, data=data, settings=clean).stdout
    want = run(gcc+flags, data=data).stdout
    assert token.findall(got) == token.findall(want), (data, got, want)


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
fixture = Path(__file__).resolve().parent/'fixture'
makefile = '''app: macros.o variadic.o driver.o
	$(LINKER) -o $@ $^
macros.o: macros.c
	$(COMPILER) -c $< -MMD
variadic.o: variadic.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include macros.d variadic.d
'''
epoch = 1700000000
with tempfile.TemporaryDirectory(prefix='cozaic-function-macro-') as tmp:
    for name, cc in (('candidate', cozaic), ('reference', gcc)):
        w = Path(tmp)/name
        (w/'local').mkdir(parents=True)
        for rel in ('macros.c', 'variadic.c', 'local/variadic.h'):
            shutil.copyfile(fixture/rel, w/rel)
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
unsigned variadic_value(void);
int main(void) { printf("%d %d %u\n", range_width(), dropped(), variadic_value()); }
''')
        for file in ('macros.c', 'local/range.h', 'variadic.c', 'local/variadic.h', 'driver.c'):
            os.utime(w/file, (epoch, epoch))
        cmd = [make, '-rR', '--no-print-directory', 'app',
               'COMPILER='+shlex.join(cc), 'LINKER='+oracle]
        run(cmd, w)
        assert (w/'macros.d').read_bytes() == b'macros.o: macros.c local/range.h\n'
        assert (w/'variadic.d').read_bytes() == b'variadic.o: variadic.c local/variadic.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+1)} 7 35\n'.encode()
        run([*cmd, '-q'], w)
        for file in ('macros.o', 'variadic.o', 'driver.o', 'app'):
            os.utime(w/file, (epoch+1, epoch+1))
        h = w/'local/range.h'
        h.write_text(h.read_text().replace(f'#define UPPER {hi}', f'#define UPPER {hi+4}'))
        os.utime(h, (epoch+2, epoch+2))
        run([*cmd, '-q'], w, status=1)
        assert b'variadic.c' not in run([*cmd, '-n'], w).stdout
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'macros.d').read_bytes() == b'macros.o: macros.c local/range.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 35\n'.encode()
        for file in ('macros.o', 'variadic.o', 'driver.o', 'app'):
            os.utime(w/file, (epoch+3, epoch+3))
        h = w/'local/variadic.h'
        h.write_text(h.read_text().replace('#define VA_BIAS 6u', '#define VA_BIAS 10u'))
        os.utime(h, (epoch+4, epoch+4))
        run([*cmd, '-q'], w, status=1)
        recipes = run([*cmd, '-n'], w).stdout
        assert b' -c variadic.c ' in recipes and b' -c macros.c ' not in recipes, recipes
        run(cmd, w)
        run([*cmd, '-q'], w)
        assert (w/'variadic.d').read_bytes() == b'variadic.o: variadic.c local/variadic.h\n'
        assert run(['./app'], w).stdout == f'{2*(hi-lo+5)} 7 39\n'.encode()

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
        (b'#define F(x,...) x , ## __VA_ARGS__\n', b'macro token pasting is unsupported'),
        (b'__VA_ARGS__\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#if defined(__VA_ARGS__)\n#endif\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#ifdef __VA_ARGS__\n#endif\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define DROP(...) 0\nDROP(__VA_ARGS__)\n', b'__VA_ARGS__ requires a variadic macro replacement'),
        (b'#define F(x) # not_a_parameter\n', b"macro '#' must precede a parameter"),
        (b'#define F(x) #\n', b"macro '#' must precede a parameter"),
        (b'#define F(x) x ## x\n', b'macro token pasting is unsupported'),
        (b'#define F(x) x %:%: x\n', b'macro token pasting is unsupported'),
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
    ):
        (w/'macros.c').write_bytes(data)
        r = run(cozaic+['-c','macros.c','-MMD'], w, status=1, settings=clean)
        assert expected in r.stderr, (data, expected, r.stderr)
        assert [(w/n).read_bytes() for n in ('macros.o', 'macros.d')] == previous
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

print(f'PASS: GCC {version} C11 tokens, 192 fixed/128 variadic/192 stringified nested probes; '
      f'Make rebuilds ISODCL {2*(hi-lo+1)}→{2*(hi-lo+5)}, variadic 35→39 and spelling 7u→9u; '
      'rejection preserves outputs')
