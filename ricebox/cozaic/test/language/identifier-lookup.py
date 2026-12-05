#!/usr/bin/env python3
"""Verify lexical bindings and callback shadowing with populated name tables."""
import argparse
import json
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
for name in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+name, type=Path, required=True)
args = parser.parse_args()
compiler, baseline, root, results = map(
    Path.resolve, (args.compiler, args.baseline, args.reference_root, args.results))
results.mkdir(parents=True, exist_ok=True)
gcc = [root/'usr/bin/gcc', '--sysroot='+str(root),
       f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
       f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']


def run(command):
    return subprocess.check_output(command, cwd=results, timeout=30)


prototype = 'void sink(const unsigned char *, unsigned long, unsigned);'
functions = '\n'.join(f'int helper_{i:03d}(void);' for i in range(96))
objects = '\n'.join(f'extern unsigned cell_{i:03d};' for i in range(96))
locals_ = '\n'.join(f'unsigned item_{i:03d} = {i};' for i in range(91))
unit = f"""{functions}
{objects}
{prototype}
unsigned use(void (*sink)(const unsigned char *, unsigned long, unsigned),
             const unsigned char *p) {{
    {locals_}
    unsigned total = item_000 + item_090;
    sink(p, total, 7);
    {{
        unsigned item_000 = 9;
        enum {{ LOCAL = 13 }};
        total += item_000 + LOCAL;
    }}
    for (unsigned item_000 = 0; item_000 < 2; item_000++) {{
        total += item_000;
    }}
    total += item_000;
    sink(p, total, 11);
    return total;
}}
void direct(const unsigned char *p) {{ sink(p, 3, 5); }}
int last_function(void) {{ return helper_095(); }}
unsigned global_references(void) {{
    unsigned total = cell_000;
    total += cell_000;
    {{
        unsigned cell_000 = 11;
        total += cell_000;
    }}
    total += cell_000;
    total += cell_095;
    total += cell_000;
    return total;
}}
"""
(results/'unit.c').write_text(unit)
(results/'peer.c').write_text(f"""{prototype}
unsigned use(void (*)(const unsigned char *, unsigned long, unsigned), const unsigned char *);
void direct(const unsigned char *);
int last_function(void);
unsigned global_references(void);
unsigned cell_000 = 3;
unsigned cell_095 = 18;
static unsigned count;
static unsigned failure;
static unsigned direct_count;
static void callback(const unsigned char *p, unsigned long n, unsigned tag) {{
    if (*p != 42 || tag != (count ? 11u : 7u) || n != (count ? 113u : 90u)) failure = 1;
    ++count;
}}
void sink(const unsigned char *p, unsigned long n, unsigned tag) {{
    if (*p != 42 || n != 3 || tag != 5) failure = 1;
    ++direct_count;
}}
int helper_095(void) {{ return 37; }}
int main(void) {{
    const unsigned char byte = 42;
    if (use(callback, &byte) != 113 || count != 2 || failure || direct_count) return 1;
    direct(&byte);
    return failure || direct_count != 1 || last_function() != 37 || global_references() != 41;
}}
""")
run([baseline, '-c', '-MMD', 'unit.c', '-o', 'baseline.o', '-MT', 'unit.o'])
run([compiler, '-c', '-MMD', 'unit.c'])
assert (results/'unit.o').read_bytes() == (results/'baseline.o').read_bytes()
assert (results/'unit.d').read_bytes() == (results/'baseline.d').read_bytes() == b'unit.o: unit.c\n'
run([*gcc, '-c', 'unit.c', '-o', 'gcc.o'])
for obj in ('unit.o', 'gcc.o'):
    run([*gcc, '-static', '-no-pie', 'peer.c', obj, '-o', 'check'])
    run(['./check'])
manifest = dict(objects=[dict(name='lexical-and-callable-shadowing', root='unit.c', object='unit.o',
                             dependencies=['unit.c'], files=[['unit.c', unit]])],
                preprocessed=[], rejects=[])
hosted = 'x86_64-linux-musl'
unicode_unit = r"""#define RÉPONDRE(nom) nom
unsigned café = R\u00c9PONDRE(13u);
unsigned \u03bb(unsigned \u00e9) {
    {
        unsigned é = 21;
        if (\U000000e9 != 21) return 0;
    }
    return é + caf\u00e9;
}
const char *\U00010400(void) {
    return __func__;
}
"""
unicode_peer = """unsigned λ(unsigned);
extern unsigned café;
const char *𐐀(void);
int main(void) {
    const char *name = 𐐀();
    return λ(4) != 17 || café != 13 || name[0] != (char)0xf0 ||
           name[1] != (char)0x90 || name[2] != (char)0x90 ||
           name[3] != (char)0x80 || name[4];
}
"""
(results/'unicode.c').write_text(unicode_unit, encoding='utf-8')
(results/'unicode-peer.c').write_text(unicode_peer, encoding='utf-8')
run([compiler, '--target='+hosted, '-c', 'unicode.c'])
run([compiler, '--target='+hosted, '-c', 'unicode-peer.c'])
for source in ('unicode', 'unicode-peer'):
    run([*gcc, '-c', source+'.c', '-o', source+'-gcc.o'])
for caller, callee in (('unicode-peer.o', 'unicode-gcc.o'), ('unicode-peer-gcc.o', 'unicode.o')):
    run([*gcc, '-static', '-no-pie', caller, callee, '-o', 'unicode-check'])
    run(['./unicode-check'])
for stem, text in (('unicode', unicode_unit), ('unicode-peer', unicode_peer)):
    source = stem + '.c'
    manifest['objects'].append(dict(name=stem, root=source, object=stem+'.o',
                                    dependencies=[source], files=[[source, text]],
                                    targetProfile=hosted))
(results/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print('PASS cached globals, callback shadowing, and UTF-8/UCN identity through mixed GCC links')
