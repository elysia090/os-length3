#!/usr/bin/env python3
"""Verify GNU visibility specifiers against independent ELF and linker oracles."""
import argparse
from pathlib import Path
import subprocess as sp
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--cozaic', required=True, type=Path)
p.add_argument('--cc', default='cc')
p.add_argument('--readelf', default='readelf')
args = p.parse_args()
compiler = [str(args.cozaic.resolve()), '--target=x86_64-linux-musl']
with tempfile.TemporaryDirectory(prefix='cozaic-visibility-') as wd:
    root = Path(wd)
    def write(name, text):
        (root / name).write_text(text, encoding='utf-8')

    def run(*argv, status=0):
        r = sp.run(argv, cwd=root, text=True, capture_output=True)
        assert r.returncode == status, f'{argv!r}: {r.returncode} != {status}\n{r.stderr}'
        return r

    write('surface.c', r'''
#define HIDDEN __attribute__((__visibility__("hidden")))
typedef int counter;
counter HIDDEN own_data = 5;
counter HIDDEN own_fn(int);
counter own_fn(int x) { return x * 2; }
extern int remote_data __attribute__((visibility("hidden")));
HIDDEN int remote_fn(int);
extern int trailing __attribute__((visibility("hid" "den"))), unmarked;
__attribute__((visibility("default"))) int unmarked = 6;
HIDDEN int trailing = 7;
int exposed(void) {
    return own_fn(own_data) + remote_fn(remote_data) + trailing + unmarked;
}
''')
    write('peer.c', '''
int remote_data = 8;
int remote_fn(int x) { return x + 3; }
''')
    write('driver.c', '''
extern int exposed(void);
int main(void) { return exposed() != 34; }
''')

    run(*compiler, '-c', 'surface.c', '-o', 'cozaic.o')
    run(args.cc, '-std=c17', '-fPIC', '-c', 'surface.c', '-o', 'gcc.o')
    run(args.cc, '-std=c17', '-fPIC', '-c', 'peer.c', '-o', 'peer.o')

    def symbols(option, target):
        return {line.split()[7]: line.split()[5]
                for line in run(args.readelf, '-W', option, target).stdout.splitlines()
                if len(line.split()) >= 8 and line.split()[0].removesuffix(':').isdigit()}

    for arm in ('cozaic', 'gcc'):
        vis = symbols('--syms', f'{arm}.o')
        for sym in ('own_fn', 'own_data', 'remote_fn', 'remote_data', 'trailing'):
            assert vis[sym] == 'HIDDEN', (arm, sym, vis)
        assert vis['exposed'] == vis['unmarked'] == 'DEFAULT'
        run(args.cc, '-no-pie', 'driver.c', f'{arm}.o', 'peer.o', '-o', arm)
        run('./'+arm)
        run(args.cc, '-shared', '-nostdlib', '-Wl,--no-undefined', f'{arm}.o', 'peer.o', '-o', f'{arm}.so')
        dyn = symbols('--dyn-syms', f'{arm}.so')
        assert set(dyn) == {'exposed', 'unmarked'}, (arm, dyn)

    negatives = {
        'conflict': ('extern __attribute__((visibility("default"))) int v; '
                     'int __attribute__((visibility("hidden"))) v;',
                     'conflicting symbol visibility'),
        'static': ('static __attribute__((visibility("hidden"))) int v;',
                   'visibility requires external linkage'),
        'mode': ('__attribute__((visibility("protected"))) int v;',
                 'only hidden and default symbol visibility are supported'),
        'packed': ('__attribute__((packed)) int v;',
                   'unsupported GNU declaration attribute'),
        'block': ('int f(void) { __attribute__((visibility("hidden"))) int v = 7; return v; }',
                  'visibility requires a file-scope object or function declaration'),
    }
    for name, (source, diagnostic) in negatives.items():
        write(f'{name}.c', source+'\n')
        r = run(*compiler, '-c', f'{name}.c', '-o', f'{name}.o', status=1)
        assert diagnostic in r.stderr and not (root / f'{name}.o').exists(), (name, r.stderr)
print('PASS GNU visibility: ELF st_other, forward/default/trailing attributes, mixed linkage, DSO export set, and 5 exact rejections')
