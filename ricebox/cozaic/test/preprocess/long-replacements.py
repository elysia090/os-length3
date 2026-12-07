#!/usr/bin/env python3
"""Wide-only long object and function replacements and rescan boundaries."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
import subprocess
import tempfile

p = ArgumentParser(description=__doc__)
p.add_argument('--wide', required=True, type=Path, help='wide-profile native build')
p.add_argument('--compact', required=True, type=Path, help='default native build')
p.add_argument('--sqlite-amalgamation', type=Path, help='optional untouched SQLite 3.54.1 sqlite3.c')
p.add_argument('--cc', default='cc', help='independent C compiler and linker')
a = p.parse_args()
wide, compact = a.wide.resolve(), a.compact.resolve()
target = '--target=x86_64-linux-musl'
cap = b'object macro template capacity exceeded\n'


def run(cwd, argv, status=0):
    r = subprocess.run(list(map(str, argv)), cwd=cwd, capture_output=True, timeout=30)
    assert r.returncode == status, (r.args, r.returncode, r.stderr)
    return r


def pp(cwd, compiler, src='unit.c', *, hosted=True, status=0):
    return run(cwd, [compiler, *([target] if hosted else []), '-E', '-P', src], status)


def replacement(name, body):
    return b'#define ' + name + b' ' + body + b'\n'


def compare_program(cwd, source, driver):
    (cwd/'unit.c').write_bytes(source)
    (cwd/'driver.c').write_text(driver)
    run(cwd, [wide, target, '-c', 'unit.c', '-o', 'unit.o', '-MD'])
    run(cwd, [a.cc, '-std=c17', 'driver.c', 'unit.o', '-o', 'observed'])
    run(cwd, [a.cc, '-std=c17', 'driver.c', 'unit.c', '-o', 'reference'])
    assert run(cwd, ['./observed']).stdout == run(cwd, ['./reference']).stdout


with tempfile.TemporaryDirectory(prefix='cozaic-literal-extent-') as temp:
    d = Path(temp)
    unit = d/'unit.c'
    body = b'(0' + b' /* gap */ + 1' * 90 + b')'
    body2 = b'(0' + b' + 1' * 90 + b')'
    chain = b'0' + b'+1' * 90 + b'+4'
    source = b''.join([
        replacement(b'LONG', body), replacement(b'LONG', body2),
        replacement(b'CHAIN', chain),
        b'''#if LONG != 90
#error literal tape changed
#endif
#define ALIAS LONG
#define STR_RAW(x) #x
#define STR(x) STR_RAW(x)
#define CAT_RAW(x,y) x##y
#define CAT(x,y) CAT_RAW(x,y)
int cycle_left=11;
#define cycle_left cycle_right
#define cycle_right cycle_left
const char *quoted(void){return STR(ALIAS);}
int pasted(void){return CAT(CHAIN,2);}
int old_value(void){return ALIAS+cycle_left;}
#undef LONG
#define LONG 17
int next_value(void){return LONG;}
''',
    ])
    compare_program(d, source, r'''#include <stdio.h>
const char *quoted(void);
int pasted(void), old_value(void), next_value(void);
int main(void){printf("%s\n%d %d %d\n",quoted(),pasted(),old_value(),next_value());}
''')
    # Only native wide hosted opts in. The previous limit still governs
    # a function body or a long definition containing names/paste at any
    # position. A lexically malformed 161st token still wins over the cap.
    first = replacement(b'LONG', body)
    unit.write_bytes(first)
    for compiler, hosted in [(compact, True), (wide, False)]:
        assert pp(d, compiler, hosted=hosted, status=1).stderr == b'unit.c:1:14: error: ' + cap
    for body in [
        b'name ' + b'1 ' * 170,
        b'1 ' * 170 + b'name',
        b'1 ## 0 ' + b'1 ' * 170,
        b'1 ' * 170 + b'1 %:%: 0',
        b'1 ' * 170 + b'__VA_ARGS__',
        b'1 ' * 170 + b'"unclosed',
    ]:
        unit.write_bytes(replacement(b'L', body))
        assert pp(d, wide, status=1).stderr == b'unit.c:1:11: error: ' + cap
    unit.write_bytes(replacement(b'M(x)', b'1 ' * 161))
    assert pp(d, wide).returncode == 0
    assert pp(d, compact, status=1).stderr == b'unit.c:1:10: error: function macro template capacity exceeded\n'
    unit.write_bytes(replacement(b'L', b'1 ' * 160 + b'"unclosed'))
    assert pp(d, wide, status=1).stderr == b'unit.c:1:331: error: unterminated literal in macro tokens\n'

    # EXACT 16,384 planned rows including 33 hosted seed rows. There
    # are two non-adjacent fifty-row holes and no tail room when adding
    # NEW's 100 rows; the allocator must pack live bodies. BORROWED
    # has no plan start to rebase, even when its slot is moved by undef.
    def parts(rows):
        return b' '.join([b'1'] * rows)

    full = replacement(b'LEFT', parts(50)) + replacement(b'MIDDLE', parts(160))
    full += replacement(b'BORROWED', chain) + replacement(b'RIGHT', parts(50))
    left = 16384-33-50-160-50
    for i in range((left+159)//160):
        full += replacement(f'SEED_{i}'.encode(), parts(min(160,left-i*160)))
    full += replacement(b'AFTERFULL', body2)
    unit.write_bytes(full + b'#define EXCESS 1\n')
    assert pp(d, wide, status=1).stderr.endswith(b'error: ' + cap)
    unit.write_bytes(full + b'#undef LEFT\n#undef RIGHT\n' + replacement(b'NEW',parts(100))
                         + b'#if BORROWED != 94 || AFTERFULL != 90\n#error lost body during compaction\n#endif\n'
                         + b'#undef NEW\n#undef BORROWED\n#define BORROWED 17\nint x=BORROWED;\n')
    assert pp(d, wide).stdout.rstrip().endswith(b'int x=17;')

    # The function body representation still uses one byte for its
    # row count and for a whole paste run's operand count.
    rem = b'x'+b'+1'*127
    unit.write_bytes(replacement(b'F(x)',rem) + b'F(3)\n')
    assert pp(d, wide).stdout.rstrip().endswith(b'3'+b'+1'*127)
    assert pp(d, wide, hosted=False, status=1).stderr.endswith(b'function macro template capacity exceeded\n')
    unit.write_bytes(replacement(b'F(x)',rem+b' 1'))
    assert pp(d, wide, status=1).stderr.endswith(b'function macro template capacity exceeded\n')
    unit.write_bytes(replacement(b'F(x)',b'x'+b'##0'*254)+b'F(1)\n')
    assert pp(d, wide).stdout.rstrip().endswith(b'1'+b'0'*254)
    unit.write_bytes(replacement(b'F(x)',b' '.join([b'x##1']*127))+b'F(2)\n')
    assert pp(d, wide).stdout.rstrip().splitlines()[-1].split()==[b'21']*127

    longer = replacement(b'RETIRE(x)', b'x'+b'+1'*120)
    units = 16384-33-241
    for i in range((units+159)//160):
        longer += replacement(f'FILL_{i}'.encode(), parts(min(160,units-i*160)))
    unit.write_bytes(longer + b'#undef RETIRE\n' + replacement(b'REUSE(x)',b'x'+b'+2'*119)
                         + b'#if REUSE(5) != 243\n#error bad wide Plan reuse\n#endif\n')
    assert not pp(d, wide).stderr

    # Route a failure in a replayed token to the use, not the spelling.
    unit.write_bytes(replacement(b'ZERO', b'(0'+b'+1'*90+b'+(1/0))') + b'#if ZERO\n#endif\n')
    diagnostic = pp(d, wide, status=1).stderr
    assert diagnostic.startswith(b'unit.c:2:5: error: ') and b'division by zero' in diagnostic, diagnostic

    if a.sqlite_amalgamation:
        source = a.sqlite_amalgamation.read_bytes()
        def definition(name):
            start = source.index(b'#define '+name)
            stop = start
            for line in source[start:].splitlines(keepends=True):
                stop += len(line)
                if not line.rstrip(b'\r\n').endswith(b'\\'):
                    return source[start:stop]
            raise AssertionError(name)

        macro = definition(b'OPFLG_INITIALIZER {')
        (d/'opflags.h').write_bytes(macro)
        compare_program(d, b'''#include "opflags.h"
static const unsigned char flags[]=OPFLG_INITIALIZER;
int count(void){return sizeof flags;}
int get(unsigned n){return flags[n];}
''', '''#include <stdio.h>
int get(unsigned), count(void);
int main(void){
    if(count()!=191)return 1;
    for(unsigned i=0;i<191;i++) printf("%02x",get(i));
}
''')
        assert (d/'unit.d').read_bytes() == b'unit.o: unit.c opflags.h\n'
        print('PASS exact SQLite OPFLG_INITIALIZER definition and all 191 bytes', sha256(macro).hexdigest())
        utf8 = definition(b'WRITE_UTF8(zOut, c)')
        (d/'utf.h').write_bytes(utf8)
        compare_program(d, b'''#include "utf.h"
typedef unsigned char u8;
unsigned encode(unsigned c, u8 *out) {
    u8 *z=out;
    WRITE_UTF8(z, c)
    return (unsigned)(z-out);
}
''', '''#include <stdio.h>
unsigned encode(unsigned, unsigned char *);
int main(void) {
    for (unsigned i=0; i<=0x10ffff; i++) {
        unsigned char buf[6]={90,90,90,90,90,90};
        unsigned n=encode(i,buf+1);
        if(!n||n>4||buf[0]!=90)return 1;
        for(unsigned j=n+1;j<6;j++)if(buf[j]!=90)return 2;
        if(fputc((int)n,stdout)==EOF||fwrite(buf+1,1,n,stdout)!=n)return 3;
    }
    return fflush(stdout)==EOF;
}
''')
        assert (d/'unit.d').read_bytes() == b'unit.o: unit.c utf.h\n'
        print('PASS exact SQLite WRITE_UTF8 definition and 1,114,112 encodings', sha256(utf8).hexdigest())

print('PASS literal extent rescan, paste, stringification, identity, diagnostics and plan compaction')
