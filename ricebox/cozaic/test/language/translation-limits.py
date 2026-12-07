#!/usr/bin/env python3
"""Translate and execute a single hosted program at the C17 translation limits."""
import argparse
import json
from pathlib import Path
import subprocess


def rows(names, width=72):
    return ',\n'.join(','.join(names[i:i + width]) for i in range(0, len(names), width))


def witness():
    external_a, external_b = ('e'*30+end for end in ('a', 'b'))
    internal_a, internal_b = ('v'*62+end for end in ('a', 'b'))
    macro_a, macro_b = ('M'*62+end for end in ('A', 'B'))
    external = [f'e{i}' for i in range(4092)] + [external_a, external_b]
    locals_ = [f'v{i}' for i in range(511)]
    params = [f'a{i}' for i in range(127)]
    fields = [f'm{i}' for i in range(1023)]
    labels = [f'case {i}:return {i};' for i in range(1023)]
    enum = [f'number{i}' for i in range(1023)]
    nested = 'int value;'
    for depth in range(63, 0, -1):
        nested = f'struct Inner{depth} {{ {nested} }} member{depth};'
    member = '.'.join(f'member{i}' for i in range(1, 64))
    definitions = '\n'.join(f'#define VAL{i} {i}' for i in range(4091))
    open_groups = '#if 1\n'*63
    close_groups = '#endif\n'*63
    switch_body = '\n        '.join(labels)
    nested_blocks = '{'*127+'return 5;'+'}'*127
    declarator = '('*63+'*'*12+'ptr'+')'*63
    expression = '('*63+'input'+')'*63
    literal = '"'+('a'*2047)+'"\n        "'+('b'*2048)+'"'
    logical_line = ' '*4086+'return 0;'
    return f"""#include "include1.h"
{definitions}
#define {macro_a} 19
#define {macro_b} 23
#define LAST({','.join(params)}) a126
{open_groups}
int {rows(external)};
int {external_a}=3, {external_b}=7;
struct Fields {{ int {rows(fields)}; }};
struct Outer {{ {nested} }};
enum Numbers {{ {rows(enum)} }};
static unsigned char large_object[65535];
static int blocks(void) {nested_blocks}
static int cases(int selector) {{
    switch(selector) {{
        {switch_body}
        default:return -1;
    }}
}}
static int parameters({','.join('int '+p for p in params)}) {{
    return a0+a126;
}}
static int block_identifiers(void) {{
    int {rows(locals_)};
    v510=9;
    return v510;
}}
static int character_limits(int input) {{
    int {declarator};
    int {internal_a}={macro_a}, {internal_b}={macro_b};
    const char text[]={literal};
    return sizeof ptr==sizeof(void *) && {expression}
        && {internal_a}+{internal_b}==42 && sizeof text==4096 && text[4094]=='b';
}}
int main(void) {{
    struct Fields fields;
    struct Outer outer;
    fields.m1022=13;
    outer.{member}.value=17;
    large_object[65534]=29;
    if ({external_a}+{external_b}!=10 || INCLUDED_LEVEL!=15
        || fields.m1022!=13 || outer.{member}.value!=17
        || sizeof large_object!=65535 || large_object[65534]!=29
        || !character_limits(1) || blocks()!=5 || cases(1022)!=1022
        || block_identifiers()!=9 || number1022!=1022 || VAL4090!=4090
        || parameters({','.join(map(str, range(127)))})!=126
        || LAST({','.join(map(str, range(127)))})!=126) return 1;
{logical_line}
}}
{close_groups}"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('compiler', 'reference-root', 'results'):
        parser.add_argument('--'+name, type=Path, required=True)
    args = parser.parse_args()
    compiler, root, out = map(Path.resolve, (args.compiler, args.reference_root, args.results))
    out.mkdir(parents=True, exist_ok=True)
    gcc = [root/'usr/bin/gcc', '--sysroot='+str(root),
           f'-B{root}/usr/libexec/gcc/x86_64-alpine-linux-musl/16.2.0/',
           f'-B{root}/usr/bin/', '-std=c17', '-pedantic-errors']
    source = 'unit.c'
    files = [[source, witness()]]
    for level in range(1, 16):
        data = f'#include "include{level+1}.h"\n' if level < 15 else '#define INCLUDED_LEVEL 15\n'
        files.append([f'include{level}.h', data])
    for name, data in files:
        (out/name).write_text(data, encoding='ascii')

    def run(command):
        return subprocess.check_output(command, cwd=out, timeout=60)

    assert run([gcc[0], '-dumpfullversion']).strip() == b'16.2.0'
    run([*gcc, '-static', source, '-o', 'reference'])
    run(['./reference'])
    run([compiler, '--target=x86_64-linux-musl', '-c', '-MMD', source])
    deps = [name for name, _ in files]
    assert (out/'unit.d').read_text() == 'unit.o: '+' '.join(deps)+'\n'
    run([*gcc, '-static', 'unit.o', '-o', 'check'])
    run(['./check'])
    manifest = dict(objects=[dict(name='combined-translation-limits', root=source, object='unit.o',
                                  dependencies=deps, files=files, targetProfile='x86_64-linux-musl')],
                    preprocessed=[], rejects=[])
    (out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
    print('PASS combined C17 translation limits with pinned GCC and Cozaic')


if __name__ == '__main__':
    main()
