#!/usr/bin/env python3
"""Ordinary SHT_NOBITS has virtual size, typed symbols and no file bytes."""
import argparse
import json
import os
from pathlib import Path
import shlex
import struct
import subprocess

from elfcheck import read_et_rel, section_bytes

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--compiler', type=Path, required=True)
parser.add_argument('--baseline', type=Path)
parser.add_argument('--results', type=Path, required=True)
parser.add_argument('--cc', default=os.environ.get('CC', 'cc'))
args = parser.parse_args()
cozaic = args.compiler.resolve()
baseline = args.baseline.resolve() if args.baseline else None
out = args.results.resolve()
out.mkdir(parents=True, exist_ok=True)
reference = [*shlex.split(args.cc), '-std=c17', '-O0', '-fno-common']
profile = '--target=x86_64-linux-musl'
manifest = dict(objects=[], preprocessed=[], rejects=[], links=[])

def run(argv, status=0):
    r = subprocess.run(argv, cwd=out, capture_output=True,
                       env={**os.environ, 'LC_ALL':'C'})
    assert r.returncode == status, (argv, r.returncode, r.stdout, r.stderr)
    return r

def write(name, text):
    (out/name).write_text(text)


def browser_case(name):
    root = name+'.c'
    return dict(name=name, root=root, files=[[root,(out/root).read_text()]],
                targetProfile=profile.split('=',1)[1])

src = r'''
_Alignas(4096) unsigned char zero_area[1048577];
unsigned char tail_zero[1048576] = { [1048575] = 0 };
char blank[1048576] = "\0" "";
float plus_zero[4] = { 0.0f }, minus_zero[4] = { -0.0f };
long double ld_zero = 0;
double _Complex complex_zero = 0;
struct Pair { int a; int b; } pair_zero = {0,0};
struct Bits { unsigned int a:2; } bits_zero = {0};
union Payload { unsigned char flags; unsigned char bytes[2]; };
union Payload late_union[524288] = { [524287].flags=0 };
int nonzero = 5;
const int read_only_zero = 0;
extern int external;
int incomplete[];
static int private_zero;
int *null_pointer;
int *p_bss = &private_zero;
int *const r_bss = &incomplete[0];
int *kept[1] = { &external };
int *erased[1] = { [0]=&external, [0]=0 };
unsigned char to_zero[2] = { [0]=17, [0]=0 };
_Thread_local int tls_zero;
_Thread_local int tls_value = 3;
unsigned char *private_block(void){ static unsigned char inside[1048576] = {0}; return inside; }
int step(int write) {
    if(write) {
        zero_area[1048576] = private_block()[1048575] = 7;
        tail_zero[1048575] = blank[1048575] = 5;
        private_zero = *r_bss = 11;
        tls_zero = 13;
    }
    return zero_area[1048576] + tail_zero[1048575] + blank[1048575] +
        private_block()[1048575] + private_zero + incomplete[0] + tls_zero;
}
'''
write('zero-fill.c',src)
run([cozaic,profile,'-MMD','-c','zero-fill.c'])
raw, rows, symbols, text_relocs = read_et_rel(out/'zero-fill.o')
sections = {r['name']:r for r in rows}
objects = {s['name']:s for s in symbols if s['type'] in (1,6)}
bss=sections['.bss']
assert (bss['type'],bss['flags'],bss['align'])==(8,3,4096)
assert bss['index']==len(rows)-1 and bss['start']<=len(raw)<16*1024
assert bss['size']>4*1024*1024
zero_objects={
    'zero_area':(1048577,4096,1),'tail_zero':(1048576,1,1),'blank':(1048576,1,1),
    'plus_zero':(16,4,1),'ld_zero':(16,16,1),'complex_zero':(16,8,1),
    'pair_zero':(8,4,1),'bits_zero':(4,4,1),'incomplete':(4,4,1),
    'late_union':(1048576,1,1),
    'private_zero':(4,4,0),'null_pointer':(8,8,1),'erased':(8,8,1),
    'to_zero':(2,1,1),'inside':(1048576,1,0),
}
z={n:s for n,s in objects.items() if s['section']==bss['index']}
assert set(z)==set(zero_objects),z
end=0
for n,s in sorted(z.items(),key=lambda x:x[1]['value']):
    size,align,bind=zero_objects[n]
    assert (s['size'],s['bind'],s['type'])==(size,bind,1),s
    start=(end+align-1)&-align
    assert s['value']==start,s
    end=start+size
assert bss['size']==end
for name,sec in {
    'nonzero':'.data','minus_zero':'.data','read_only_zero':'.rodata',
    'p_bss':'.data','r_bss':'.data.rel.ro','kept':'.data',
    'tls_zero':'.tbss','tls_value':'.tdata',
}.items():
    assert objects[name]['section']==sections[sec]['index'],name
assert objects['external']['section']==objects['external']['size']==0
assert all(o['section']!=0xfff2 for o in objects.values()) # no SHN_COMMON
m=objects['minus_zero']['value']; data=section_bytes(raw,sections['.data'])
assert data[m:m+16]==struct.pack('<4f',-0.0,0.0,0.0,0.0)
assert (sections['.tbss']['type'],sections['.tbss']['flags'])==(8,0x403)
assert (sections['.tdata']['type'],sections['.tdata']['flags'])==(1,0x403)
s_rela=struct.Struct('<QQq')
for name, dest in {'.rela.data':('private_zero','external'),'.rela.data.rel.ro':('incomplete',)}.items():
    syms=tuple(symbols[info>>32]['name'] for where,info,a in s_rela.iter_unpack(section_bytes(raw,sections[name])))
    assert syms==dest,(name,syms)
assert 'inside' in {symbols[info>>32]['name'] for where,info,a in text_relocs}

write('driver.c',r'''
#include <stdint.h>
#include <math.h>
extern unsigned char zero_area[1048577],tail_zero[1048576];
extern char blank[1048576];
extern float plus_zero[4],minus_zero[4];
extern long double ld_zero;
extern double _Complex complex_zero;
extern union Payload { unsigned char flags; unsigned char bytes[2]; } late_union[524288];
extern int nonzero,*p_bss,*const r_bss,*kept[1],*erased[1],*null_pointer;
extern const int read_only_zero;
extern unsigned char to_zero[2];
extern _Thread_local int tls_zero,tls_value;
int external=19;
int private_zero=999;
int step(int);
unsigned char *private_block(void);
int main(void) {
    if ((uintptr_t)zero_area % 4096 || step(0) || !private_block() ||
        plus_zero[0] || !signbit(minus_zero[0]) || signbit(minus_zero[1]) ||
        ld_zero || complex_zero || late_union[524287].flags || null_pointer || erased[0] || to_zero[0] ||
        nonzero!=5 || read_only_zero || *kept[0]!=19 || *p_bss ||
        tls_zero || tls_value!=3) return 1;
    if (step(1)!=59 || *p_bss!=11 || *r_bss!=11 || tls_zero!=13 ||
        private_zero!=999 || zero_area[1048576]!=7 || tail_zero[1048575]!=5 ||
        blank[1048575]!=5 || private_block()[1048575]!=7) return 2;
    return 0;
}
''')
run([*reference,'-c','zero-fill.c','-o','zero-fill-gcc.o'])
for obj in ('zero-fill.o','zero-fill-gcc.o'):
    for link in ('-no-pie','-pie'):
        run([*reference,link,'-Wl,-z,text','driver.c',obj,'-o','linked'])
        run(['./linked'])

# Virtual boundaries: inspect the ET_REL; do not allocate/link 4 GiB.
write('virtual-edge.c','unsigned char edge[4294967295UL] = { [4294967294UL]=0 };\n')
run([cozaic,profile,'-c','virtual-edge.c'])
edge, es, ey, _ = read_et_rel(out/'virtual-edge.o')
last = es[-1]
assert last['name']=='.bss' and last['type']==8 and last['size']==4294967295 and len(edge)<1024
assert next(s for s in ey if s['name']=='edge')['size']==4294967295
held = tuple((out/n).read_bytes() for n in ('zero-fill.o','zero-fill.d'))
for label,src,diag in [
    ('virtual-overflow','unsigned char huge[4294967296UL];','zero-fill section exceeds 32-bit layout capacity'),
    ('aggregate-overflow','unsigned char chunk[4294967295UL];\nunsigned char tiny;','zero-fill section exceeds 32-bit layout capacity'),
    ('aligned-overflow','unsigned char chunk[4294967295UL];\n_Alignas(64) unsigned char tiny;','zero-fill section exceeds 32-bit layout capacity'),
    ('nonzero-material','unsigned char x[1048576] = { [1048575]=1 };','initialized global objects exceed storage capacity'),
    ('readonly-material','const unsigned char x[1048576] = {0};','initialized global objects exceed storage capacity'),
    ('tls-bounded','_Thread_local unsigned char x[1048576];','global object exceeds output capacity'),
]:
    write(label+'.c',src+'\n')
    failure=run([cozaic,profile,'-c','-MMD','-MF','zero-fill.d','-o','zero-fill.o',label+'.c'],1)
    assert diag.encode() in failure.stderr and not failure.stdout,(label,failure)
    (out/(label+'.stderr')).write_bytes(failure.stderr)
    file, line, column, reason = failure.stderr.decode().strip().split(':',3)
    assert file==label+'.c' and reason.startswith(' error: '),failure.stderr
    manifest['rejects'].append(dict(**browser_case(label), diagnostic=dict(
        file=file, line=int(line), column=int(column), reason=reason.removeprefix(' error: '))))
    assert tuple((out/n).read_bytes() for n in ('zero-fill.o','zero-fill.d'))==held

# Preserve the preexisting section layout byte-for-byte when no ordinary
# zero-fill section is required, including live TLS/relocation sections.
write('unchanged.c','''int data=17; const int frozen=0; extern int x; int *p=&x;
_Thread_local int tls; int read_value(void){return tls+*p+data;}
''')
run([cozaic,profile,'-c','unchanged.c'])
unchanged, us, _, _ = read_et_rel(out/'unchanged.o')
assert '.bss' not in {r['name'] for r in us}
if baseline:
    run([baseline,profile,'-c','unchanged.c','-o','old.o'])
    assert (out/'old.o').read_bytes()==unchanged
for name in ('virtual-edge','unchanged','zero-fill'):
    manifest['objects'].append(dict(**browser_case(name), object=name+'.o',
                                    dependencies=[name+'.c']))
(out/'manifest.json').write_text(json.dumps(manifest, indent=2)+'\n')
print(f'PASS {bss["size"]:,} zero-fill bytes in {len(raw):,}-byte ELF, GCC mixed links, virtual limits and unchanged non-BSS')
