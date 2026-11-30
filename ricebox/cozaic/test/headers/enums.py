#!/usr/bin/env python3
"""Compare ordinary enumerators with pinned GCC and exercise real header builds."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--compiler', type=Path, required=True)
p.add_argument('--reference-root', type=Path, required=True)
p.add_argument('--baseline', type=Path)
p.add_argument('--results', type=Path, required=True)
a = p.parse_args()
cc = [str(a.compiler.resolve())]
root = a.reference_root.resolve()
out = a.results.resolve()
fix = Path(__file__).resolve().parent / 'fixture'
env = {**os.environ, 'LC_ALL': 'C'}
for key in ('MAKEFLAGS', 'MFLAGS', 'MAKEOVERRIDES', 'GNUMAKEFLAGS', 'MAKEFILES',
            'CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'SUNPRO_DEPENDENCIES'):
    env.pop(key, None)
clean = {**env, 'PATH': ''}
host = os.environ.get('CC_LINKER', 'cc')


def run(cmd, work=None, *, status=0, settings=env):
    r = subprocess.run(cmd, cwd=work, capture_output=True, env=settings, timeout=30)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


gcc = [str(root/'usr/bin/gcc')]
ver = run(gcc+['-dumpfullversion']).stdout.strip().decode()
target = run(gcc+['-dumpmachine']).stdout.strip().decode()
assert ver == '16.2.0', ver
gcc += [f'-B{root}/usr/libexec/gcc/{target}/{ver}/', f'-B{root}/usr/bin/', '-std=c11', '-pedantic-errors']
make = str(root/'usr/bin/make')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
headers = (
    ('linux/sunrpc/debug.h','local/sunrpc-debug.h',8,
     '77ff8c12b262a8700eed4ad88d9a90f39a8cf40ce728e2532f3bf22a76293def'),
    ('linux/snmp.h','local/snmp.h',296,
     '4dec78d89ff1f77abf04d1ed7ac31fab7348bd0bcf9c28d0a5682e43ebb8cafb'),
    ('linux/hw_breakpoint.h','local/hw_breakpoint.h',14,
     '7685eac93f14fc7dad4bcec61bb0dcda4630409dfd9acf3be4ffd31c4df43223'),
)
names = []
out.mkdir(parents=True,exist_ok=True)
(out/'local').mkdir(exist_ok=True)
for path,dest,count,digest in headers:
    data = (root/'usr/include'/path).read_bytes()
    assert hashlib.sha256(data).hexdigest() == digest
    (out/dest).write_bytes(data)
    # Extract names only; GCC, not this script, supplies their values and types.
    declarations = re.sub(rb'/\*.*?\*/',b'',data,flags=re.S)
    current = [match.group(1) for body in re.findall(rb'\benum\s*\{([^}]*)\}',declarations,re.S)
               for clause in body.split(b',') if clause.strip()
               if (match := re.fullmatch(rb'\s*([A-Za-z_]\w*)(?:\s*=\s*[^,]+)?\s*',clause))]
    assert len(current)==count,(path,len(current))
    names.extend(current)
assert len(names)==len(set(names))==318
count_names=len(names)

include = (b'#include "local/sunrpc-debug.h"\n#include "local/snmp.h"\n'
           b'#include "local/hw_breakpoint.h"\n#include "local/sunrpc-debug.h"\n')
select = b'int enum_header_value(int n){\n'+b''.join(
    b'    if(n==%d)return %s;\n'%(i,name) for i,name in enumerate(names))+b'    return -1;\n}\n'
limits=(b'__ICMPMSG_MIB_MAX',b'__ICMP6MSG_MIB_MAX')
select+=b'int icmp_limit(void){return __ICMPMSG_MIB_MAX;}\nint icmp6_limit(void){return __ICMP6MSG_MIB_MAX;}\n'
with tempfile.TemporaryDirectory(prefix='cozaic-enum-ref-') as tmp:
    w = Path(tmp)
    shutil.copytree(out/'local',w/'local')
    pinned=[*names,*limits]
    (w/'values.c').write_bytes(include+b''.join(
        b'_Static_assert(_Generic(%s,int:1,default:0),"int constant");\n'%name for name in pinned)+
        b'const int expected[]={'+b','.join(pinned)+b'};\n')
    (w/'driver.c').write_text('#include <stdio.h>\nextern const int expected[];\n'
                             'int main(void){for(int i=0;i<320;i++)printf("%d\\n",expected[i]);}\n')
    run(gcc+['-c','values.c','-o','values.o'],w)
    run([host,'driver.c','values.o','-o','dump'],w)
    values = [int(v) for v in run(['./dump'],w).stdout.split()]
    assert len(values)==count_names+len(limits) and values[:8]==list(range(1,9)) and values[-2:]==[512,512]

source=include+select
(out/'enum-full.c').write_bytes(source)

table = dict(zip(pinned,values))
mask_changes=(b'HW_BREAKPOINT_W',b'HW_BREAKPOINT_RW',b'HW_BREAKPOINT_INVALID')
assert [table[name] for name in mask_changes]==[2,3,7]
mask= ' || '.join(f'i=={names.index(name)}' for name in mask_changes)
canonical = re.sub(rb'\b[A-Za-z_]\w*\b',lambda m:str(table[m[0]]).encode() if m[0] in table else m[0],select)
driver = f"""#include <stdio.h>
int enum_header_value(int), icmp_limit(void), icmp6_limit(void);
static const int expected[]={{ {','.join(map(str,values[:-2]))} }};
int main(int argc, char **argv){{
    (void)argv;
    for(int i=0;i<{count_names};i++)if(enum_header_value(i)!=expected[i]+((argc==3 && ({mask}))?6:0))return 1;
    if(enum_header_value(-1)!=-1 || enum_header_value({count_names})!=-1)return 2;
    if(icmp_limit()!={values[-2]}+(argc!=1) || icmp6_limit()!={values[-1]})return 3;
    printf("318 enum constants; ICMP limits %d %d\\n",icmp_limit(),icmp6_limit());
    return 0;
}}
"""
(out/'enum-full-driver.c').write_text(driver)
epoch = 1700000000
deps = b'enum-full.o: enum-full.c local/sunrpc-debug.h local/snmp.h local/hw_breakpoint.h\n'

def verify_deps(contents, lane):
    if lane=='candidate':
        assert contents==deps,contents
    else:
        # GCC may fold a rule with several long prerequisite names.
        assert contents.replace(b'\\\n',b'').split()==deps.split(),contents
with tempfile.TemporaryDirectory(prefix='cozaic-enum-make-') as tmp:
    for lane,compiler in (('candidate',cc),('reference',gcc)):
        w=Path(tmp)/lane
        w.mkdir()
        shutil.copytree(out/'local',w/'local')
        (w/'enum-full.c').write_bytes(source)
        (w/'driver.c').write_text(driver)
        (w/'other.c').write_text('int unrelated(void){return 7;}\n')
        (w/'Makefile').write_text("""app: enum-full.o driver.o other.o
	$(LINKER) -o $@ $^
enum-full.o: enum-full.c
	$(COMPILER) -c $< -MMD
%.o: %.c
	$(LINKER) -c $<
-include enum-full.d
""")
        for f in w.rglob('*'):
            if f.is_file():os.utime(f,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+shlex.join(compiler),'LINKER='+host]
        run(cmd,w)
        verify_deps((w/'enum-full.d').read_bytes(),lane)
        assert run(['./app'],w).stdout==b'318 enum constants; ICMP limits 512 512\n'
        run([*cmd,'-q'],w)
        before=(w/'enum-full.o').read_bytes()
        if lane=='candidate':
            (out/'enum-full.o').write_bytes(before)
            (w/'number.c').write_bytes(canonical)
            run(cc+['-c','number.c'],w,settings=clean)
            assert (w/'number.o').read_bytes()==before
            if a.baseline:
                run([str(a.baseline.resolve()),'-c','number.c','-o','baseline.o'],w,settings=clean)
                assert (w/'baseline.o').read_bytes()==before
            assert all(name+b'\0' not in before for name in names)
            assert b'There are no relocations' in run(['readelf','-Wr','enum-full.o'],w).stdout
        outputs=('enum-full.o','driver.o','other.o','app')
        edits=(
            ('local/snmp.h',rb'(?m)^(#define[ \t]+__ICMPMSG_MIB_MAX[ \t]+)512(?=[ \t]*/\*)',rb'\g<1>513',['icmp']),
            # Change the primitive write bit only; both masks derive it.
            ('local/hw_breakpoint.h',rb'(?m)^([ \t]*HW_BREAKPOINT_W[ \t]*=[ \t]*)2,',rb'\g<1>8,',['icmp','mask']),
        )
        for turn,(header,pattern,replacement,args) in enumerate(edits):
            stamp=epoch+2*turn+1
            for f in outputs:os.utime(w/f,(stamp,stamp))
            changed=w/header
            raw=changed.read_bytes()
            text,n=re.subn(pattern,replacement,raw)
            assert n==1
            changed.write_bytes(text)
            os.utime(changed,(stamp+1,stamp+1))
            run([*cmd,'-q'],w,status=1)
            run(cmd,w)
            assert {f for f in outputs if (w/f).stat().st_mtime_ns!=stamp*10**9}=={'enum-full.o','app'}
            after=(w/'enum-full.o').read_bytes()
            assert before!=after
            verify_deps((w/'enum-full.d').read_bytes(),lane)
            assert run(['./app',*args],w).stdout==b'318 enum constants; ICMP limits 513 512\n'
            run([*cmd,'-q'],w)
            before=after

repo=fix.parents[3]
example=(fix/'local/enum_words.h').read_bytes()
for line in example.splitlines()[:2]:
    assert line in (repo/'you/src/re/dfa.h').read_bytes()
assert b'O_CLOEXEC = 02000000' in example and b'O_CLOEXEC = 02000000' in (repo/'toolchain/sys.h').read_bytes()
assert b'ONTO = 4 /* MOVE_MOUNT_F_EMPTY_PATH */ | 0x10' in (repo/'muk/src/muk.c').read_bytes()

# Typed OR witness, kept separate so all previous fixtures stay byte-for-byte.
mask_atoms=(
    (b'4 | 0x10',20),
    (b'1u | 2',3),
    (b'Mask1 | 0x4U | 8 | 16',31),
    (b'-7 | +2',-5),
    (b'-1 | 0 | 127',-1),
    (b'-4294967295u | 2',3),
    (b'0x7fffffffu | 0u',2147483647),
)
mask_decls=b'enum {\n'+b''.join(b'    Mask%d = %s,\n'%(i,spelling) for i,(spelling,_) in enumerate(mask_atoms))+b'};\n'
body = lambda values: (b'int enum_mask_word(int n){\n'+b''.join(
    b'    if(n==%d)return %s;\n'%(i,spelling) for i,spelling in enumerate(values))+b'    return -7;\n}\n')
mask_literal=lambda n: str(n).encode() if n>=0 else b'(int)0x%08xU'%(n&0xffffffff)
mask_source=mask_decls+body(b'Mask%d'%i for i in range(len(mask_atoms)))
mask_plain=body(mask_literal(n) for _,n in mask_atoms)
mask_driver="""int enum_mask_word(int);
int main(void){
    static const int want[]={20,3,31,-5,-1,3,2147483647};
    for(int i=0;i<7;i++)if(enum_mask_word(i)!=want[i])return 1;
    return enum_mask_word(7)!=-7;
}
"""
(out/'enum-or.c').write_bytes(mask_source)
(out/'enum-or-driver.c').write_text(mask_driver)
with tempfile.TemporaryDirectory(prefix='cozaic-enum-or-') as tmp:
    w=Path(tmp)
    (w/'mask.c').write_bytes(mask_source)
    (w/'plain.c').write_bytes(mask_plain)
    (w/'driver.c').write_text(mask_driver)
    run(cc+['-c','mask.c','-o','native.o'],w,settings=clean)
    run(gcc+['-c','mask.c','-o','reference.o'],w)
    run(cc+['-c','plain.c','-o','literal.o'],w,settings=clean)
    native=(w/'native.o').read_bytes()
    assert native==(w/'literal.o').read_bytes()
    if a.baseline:
        run([str(a.baseline.resolve()),'-c','plain.c','-o','baseline.o'],w,settings=clean)
        assert native==(w/'baseline.o').read_bytes()
    for obj in ('native.o','reference.o'):
        run([host,'driver.c',obj,'-o','verify'],w)
        run(['./verify'],w)
    (out/'enum-or.o').write_bytes(native)

with tempfile.TemporaryDirectory(prefix='cozaic-enum-boundaries-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    shutil.copyfile(fix/'enum_words.c',w/'enum_words.c')
    shutil.copyfile(fix/'local/enum_words.h',w/'local/enum_words.h')
    shutil.copyfile(fix.parent/'enum_words_driver.c',w/'driver.c')
    for lane,compiler in (('native',cc),('reference',gcc)):
        run(compiler+['-c','enum_words.c','-o',lane+'.o'],w)
        run([host,'driver.c',lane+'.o','-o','test-enum'],w)
        run(['./test-enum'],w)
    count=384
    def hash_bin(text):
        h=2166136261
        for c in text:
            h=((h^c)*16777619)&0xffffffff
        return h%512
    # Fixed distinct spellings with the same start bucket.
    seen={}
    for i in range(513):
        spelling=f'Entry{i}'.encode()
        key=hash_bin(spelling)
        if key in seen:
            first,second=seen[key],spelling
            break
        seen[key]=spelling
    generated=[first,second]+[f'Capacity{i}'.encode() for i in range(count-2)]
    body=b'enum {'+b','.join(generated)+b'};\n'
    seed=body+b'int f(void){return '+second+b'+'+generated[-1]+b';}\n'
    (w/'t.c').write_bytes(seed)
    (w/'plain.c').write_bytes(b'int f(void){return 1+383;}\n')
    run(cc+['-c','t.c','-MMD'],w,settings=clean)
    run(cc+['-c','plain.c'],w,settings=clean)
    assert (w/'t.o').read_bytes()==(w/'plain.o').read_bytes()
    kept=[(w/f).read_bytes() for f in ('t.o','t.d')]
    failures=[
        (b'int f(void){return Later;}\nenum { Later=1 };',b'unknown variable',1),
        (b'int x=Later; enum { Later=1 };',b'expected scalar integer initializer',1),
        (b'enum { First=Later, Later=1 };',b'expected one integer or earlier enumerator',1),
        (b'enum { Self=Self };',b'expected one integer or earlier enumerator',1),
        (b'enum { High=2147483647, Next };',b'implicit enumerator overflows int',1),
        (b'enum { High=0x80000000u };',b'enumerator value is outside int',1),
        (b'enum { High=-1 | 0u };',b'enumerator value is outside int',1),
        (b'enum { High=0x80000000u | 0 };',b'enumerator value is outside int',1),
        (b'enum { High=0x7fffffffu | 0u, Next };',b'implicit enumerator overflows int',1),
        (b'enum { High=-1 | Later, Later=1 };',b'expected one integer or earlier enumerator',1),
        (b'enum { Name=1 | };',b'expected one integer or earlier enumerator',1),
        (b'enum { Name=1 || 2 };',b'expected } after enum constants',0),
        (b'enum { Name=1 | (2 | 4) };',b'expected one integer or earlier enumerator',0),
        (b'enum { First=-1u };',b'enumerator value is outside int',1),
        (b'enum { Same=1, Same=1 };',b'enumerator conflicts',1),
        (b'enum { Name=1 }; enum { Name=1 };',b'enumerator conflicts',1),
        (b'int Name=1; enum { Name=1 };',b'enumerator conflicts',1),
        (b'enum { Name=1 }; int Name=1;',b'enumerator conflicts',1),
        (b'int Name(void); enum { Name=1 };',b'enumerator conflicts',1),
        (b'enum { Name=1 }; int Name(void);',b'conflicting function declaration',1),
        (b'typedef int Name; enum { Name=1 };',b'enumerator conflicts',1),
        (b'enum { Name=1 }; typedef int Name;',b'typedef conflicts',1),
        (b'enum { Name=1 }; int f(void){Name=3;return Name;}',b'assignment needs a writable lvalue',1),
        (b'enum { Name=1 }; int f(void){return Name++;}',b'increment needs a writable scalar lvalue',1),
        (b'enum { Name=4 }; int f(int Name){int a[Name];return 0;}',b'expected constant array length',0),
        (b'enum { Name=0 }; int f(void){int a[Name];return 0;}',b'zero-length arrays',1),
        (b'enum { Name=-1 }; int f(void){int a[Name];return 0;}',b'automatic array frame exceeds capacity',1),
        (b'enum Tag { Name=1 }; int f(void){return Name;}',b'only anonymous file-scope enum',0),
        (b'int f(void){enum { Name=1 };return Name;}',b'only anonymous file-scope enum',0),
        (b'enum { Name=1 } x; int f(void){return Name;}',b'expected ; after anonymous enum',0),
        (b'enum { Name=(1<<2) }; int f(void){return Name;}',b'expected one integer or earlier enumerator',0),
        (b'enum { }; int f(void){return 0;}',b'expected enumerator name',1),
        (body+b'enum { Extra }; int f(void){return 0;}',b'too many enumerators',0),
    ]
    for source,reason,status in failures:
        (w/'t.c').write_bytes(source+b'\n')
        result=run(cc+['-c','t.c','-MMD'],w,status=1,settings=clean)
        assert reason in result.stderr,(source[:100],result.stderr)
        assert kept==[(w/f).read_bytes() for f in ('t.o','t.d')]
        run(gcc+['-c','t.c','-o','reference-bounds.o'],w,status=status)
    assert not list(w.rglob('.cozaic-*.tmp'))

print('PASS: GCC 16.2 strict C11 values/types for 318 names and both MIB limits from three full raw headers; '
      'literal ELF identity, no enum symbols or relocs, Make 4.4.1 numeric macro and derived mask edits, '
      'Ricebox consumers, capacity/collision and fail-closed scope boundaries')
