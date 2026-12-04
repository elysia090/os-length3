#!/usr/bin/env python3
"""Exercise AMD64 register and stack call boundaries through 127 arguments."""
import argparse
import os
from pathlib import Path
import shlex
import subprocess


def fixtures():
    for count in (0, 16, 17, 21, 22, 127):
        types = ['long'] * (count - 1) + ['const char *'] if count else []
        names = [f'a{i}' for i in range(count)]
        params = ','.join(f'{t} {n}' for t, n in zip(types, names)) or 'void'
        values = [f"{101 + i}L" for i in range(count - 1)]
        if count:
            values.append('"ab"')
        arguments = ",".join(values)
        checks = ''.join(f'    if (a{i} != {101+i}L) return {i + 1};\n'
                         for i in range(count - 1))
        if count:
            checks += f"""    int first = *a{count - 1};
    a{count - 1}++;
    if (first != 'a' || *a{count - 1} != 'b') return 152;
"""
        result = 900 + count
        head = f'long pick({params});\ntypedef long (*Picker)({params});\n'
        peer = f'long pick({params}) {{\n{checks}    return {result}L;\n}}\n'
        caller = head + f"""static Picker source(void) {{ return pick; }}
int main(void) {{
    Picker home = pick;
    if (pick({arguments}) != {result}L) return 1;
    if (home({arguments}) != {result}L) return 2;
    if (source()({arguments}) != {result}L) return 3;
    return 0;
}}
"""
        yield f'integer-{count}', caller, peer

    head = """struct Mix { double real; long integer; };
struct Aligned { _Alignas(32) long stored; };
struct Result { long first,second,third; };
"""
    types = ['long', 'double', 'struct Mix', 'long double', 'struct Aligned']
    values = ['13L', '2.25', '(struct Mix){5.5,37}', '7.5L', '(struct Aligned){29}']
    predicates = ['a{0} != 13L', 'a{0} != 2.25',
                  'a{0}.real != 5.5 || a{0}.integer != 37',
                  'a{0} != 7.5L', 'a{0}.stored != 29']
    params = ','.join(f'{types[i % len(types)]} a{i}' for i in range(127))
    arguments = ','.join(values[i % len(values)] for i in range(127))
    checks = ''.join(f'    if ({predicates[i % len(predicates)].format(i)}) return bad;\n'
                     for i in range(127))
    peer = head + f"""struct Result mix({params}) {{
    struct Result bad = {{0,0,0}};
{checks}    return (struct Result){{11,12,13}};
}}
"""
    caller = head + f"""struct Result mix({params});
typedef struct Result (*Mixed)({params});
static Mixed source(void) {{ return mix; }}
int main(void) {{
    struct Result r = source()({arguments});
    return !(r.first == 11 && r.second == 12 && r.third == 13);
}}
"""
    yield 'mixed-127', caller, peer

    values = ','.join(f'{i}L' if i % 2 else f'{i}.25f' for i in range(1, 127))
    caller = f"""long read_variadic(int,...);
int main(void) {{
    return read_variadic(9,{values}) != 913L;
}}
"""
    peer = """long read_variadic(int tag,...) {
    __builtin_va_list ap;
    __builtin_va_start(ap,tag);
    long result = tag == 9 ? 913L : 0L;
    for (int i=1; i<127; i++) {
        if (i%2) {
            if (__builtin_va_arg(ap,long) != (long)i) result = 0L;
        } else if (__builtin_va_arg(ap,double) != (double)i + 0.25) result = 0L;
    }
    __builtin_va_end(ap);
    return result;
}
"""
    yield 'variadic-127', caller, peer


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--compiler', type=Path, required=True)
    p.add_argument('--baseline', type=Path)
    p.add_argument('--objects', type=Path, help='use objects emitted by the Chrome ABI runner')
    p.add_argument('--results', type=Path, required=True)
    p.add_argument('--cc', default=os.environ.get('CC', 'cc'))
    o = p.parse_args()
    root = o.results.resolve()
    root.mkdir(parents=True, exist_ok=True)
    native = o.compiler.resolve()
    baseline = o.baseline.resolve() if o.baseline else None
    cc = shlex.split(o.cc)
    objects = o.objects.resolve() if o.objects else None

    def execute(*argv, status=0):
        r = subprocess.run(argv, cwd=root, capture_output=True, timeout=45,
                           env=dict(os.environ, LC_ALL='C'))
        assert r.returncode == status, (argv, r.returncode, status, r.stdout, r.stderr)
        return r.stderr

    links = 0
    for case, caller, definition in fixtures():
        for role, source in (('caller', caller), ('definition', definition)):
            stem = case + '-' + role
            src = stem + '.c'
            (root / src).write_text(source)
            execute(*cc, '-std=c17', '-pedantic-errors', '-c', src, '-o', stem + '.gcc.o')
            execute(native, '-c', src, '-o', stem + '.o')
            if objects:
                assert (objects / (stem + '.o')).read_bytes() == (root / (stem + '.o')).read_bytes()
            if baseline and case in ('integer-0', 'integer-16'):
                execute(baseline, '-c', src, '-o', 'before.o')
                assert (root / 'before.o').read_bytes() == (root / (stem + '.o')).read_bytes()
        for a, b in (('gcc', 'cozaic'), ('cozaic', 'gcc'), ('cozaic', 'cozaic')):
            def object_for(role, tool):
                stem = case + '-' + role
                if tool == 'gcc':
                    return stem + '.gcc.o'
                return (objects or root) / (stem + '.o')
            exe = root / f'{case}-{a}-{b}'
            execute(*cc, object_for('caller', a), object_for('definition', b), '-o', exe)
            execute(exe)
            links += 1

    if baseline:
        for stem in ('integer-17-caller', 'integer-17-definition'):
            bad = execute(baseline, '-c', stem + '.c', '-o', 'before.o', status=1)
            assert b'too many parameters' in bad

    for name, text, diagnostic in [
        ('parameter-limit', 'long f(' + ','.join(f'long a{i}' for i in range(128)) + ');\n',
         b'too many parameters'),
        ('argument-limit', 'long f(int,...);\nlong g(void){return f(' + ','.join(['1'] * 128) + ');}\n',
         b'too many call arguments'),
    ]:
        source = name + '.c'
        (root / source).write_text(text)
        artifact = root / (name + '.o')
        deps = artifact.with_suffix('.d')
        artifact.write_bytes(b'previous object\n')
        deps.write_bytes(b'previous dependencies\n')
        error = execute(native, '-MD', '-c', source, '-o', artifact, status=1)
        assert diagnostic in error and artifact.read_bytes() == b'previous object\n'
        assert deps.read_bytes() == b'previous dependencies\n'

    print(f'PASS {links} linked programs, {"Chrome Worker" if objects else "native Cozaic"} / GCC; '
          '127 named/actual arguments, indirect calls, variadics and preserved output on 128')


if __name__ == '__main__':
    main()
