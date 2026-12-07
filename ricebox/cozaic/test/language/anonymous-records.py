#!/usr/bin/env python3
"""Compare qualified anonymous C17 members without relaxing tagged declarations."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--compiler',type=Path,required=True)
    p.add_argument('--baseline',type=Path)
    p.add_argument('--cc',default=os.environ.get('CC','cc'))
    p.add_argument('--results',type=Path,required=True)
    a=p.parse_args()
    out, compiler=a.results.resolve(),a.compiler.resolve()
    baseline=a.baseline.resolve() if a.baseline else None
    cc=shlex.split(a.cc)
    out.mkdir(parents=True,exist_ok=True)
    manifest=dict(objects=[],preprocessed=[],rejects=[])

    def run(*argv,status=0):
        r=subprocess.run(argv,cwd=out,capture_output=True,timeout=40,env=dict(os.environ,LC_ALL='C'))
        assert r.returncode==status,(argv,r.returncode,r.stdout,r.stderr)
        return r.stderr

    def source(name,text):
        path=name+'.c'
        (out/path).write_text(text)
        return path,dict(name=name,root=path,files=[[path,text]],dependencies=[path])

    def object_case(name,text,trailing):
        path,entry=source(name,text)
        obj=name+'.o'
        run(compiler,'-MD','-c',path,'-o',obj)
        assert (out/(name+'.d')).read_text()==f'{obj}: {path}\n'
        run(*cc,'-std=c17','-pedantic-errors',path,'-o','gcc-out')
        run(out/'gcc-out')
        run(*cc,obj,'-o','cozaic-out')
        run(out/'cozaic-out')
        if baseline:
            before=run(baseline,'-c',path,'-o','before.o',status=1)
            assert before.endswith(b'error: expected declaration name\n'),before
        normal=name+'-trailing.c'
        (out/normal).write_text(trailing)
        run(compiler,'-c',normal,'-o','alternate.o')
        assert (out/'alternate.o').read_bytes()==(out/obj).read_bytes()
        if baseline:
            run(baseline,'-c',normal,'-o','before.o')
            assert (out/'before.o').read_bytes()==(out/obj).read_bytes()
        manifest['objects'].append(dict(entry,object=obj))

    def reject_case(name,text,reason,line,unchanged=False):
        path,entry=source(name,text)
        (out/'keep.o').write_bytes(b'old object\n')
        (out/'keep.d').write_bytes(b'old depfile\n')
        diagnostic=run(compiler,'-MD','-c',path,'-o','keep.o',status=1)
        if baseline and unchanged:
            assert diagnostic==run(baseline,'-MD','-c',path,'-o','keep.o',status=1)
        match=re.fullmatch(rb'([^:\n]+):(\d+):(\d+): error: ([^\n]+)\n',diagnostic)
        assert match and (match[1].decode(),int(match[2]),match[4].decode())==(
            path,line,reason),diagnostic
        assert (out/'keep.o').read_bytes()==b'old object\n' and (out/'keep.d').read_bytes()==b'old depfile\n'
        run(*cc,'-std=c17','-pedantic-errors','-c',path,'-o','reference.o',status=1)
        manifest['rejects'].append(dict(entry,diagnostic=dict(file=path,line=line,column=int(match[3]),reason=reason)))

    const='''struct A {char lead; const struct {long protected;};};
static struct A data={.protected=41};
_Static_assert(_Generic(&data.protected,const long *:1,default:0),"promoted qualifier");
int main(void){return data.protected!=41;}
'''
    object_case('const-structure',const,const.replace(
        'const struct {long protected;};','struct {long protected;} const;'))

    vol='''struct A {int lead; volatile union {unsigned long wide; int short_one;}; int tail;};
static struct A data={.wide=7,.tail=15};
_Static_assert(_Generic(&data.wide,volatile unsigned long *:1,default:0),"promoted qualifier");
int main(void){data.wide+=2;return data.wide+data.tail!=24;}
'''
    object_case('volatile-union',vol,vol.replace(
        'volatile union {unsigned long wide; int short_one;};',
        'union {unsigned long wide; int short_one;} volatile;'))

    nested='''struct Tagged {int value;};
struct A {
    struct Tagged direct;
    const volatile struct { struct { long held; }; };
};
static struct A data={.direct={9},.held=31};
_Static_assert(_Generic(&data.held,const volatile long *:1,default:0),"nested qualifiers");
int main(void){return data.direct.value+data.held!=40;}
'''
    object_case('nested-qualified',nested,nested.replace(
        'const volatile struct { struct { long held; }; };',
        'struct { struct { long held; }; } volatile const;'))

    aligned='''struct A {char lead; _Alignas(32) struct {int promoted;};};
_Static_assert(_Alignof(struct A)==32,"alignment");
_Static_assert(__builtin_offsetof(struct A,promoted)==32,"offset");
int main(void){return sizeof(struct A)!=64;}
'''
    object_case('aligned-anonymous',aligned,aligned.replace(
        '_Alignas(32) struct {int promoted;};','struct {int promoted;} _Alignas(32);'))

    reject_case('cannot-write-const','struct A {const struct {int held;};};\n'
                'void f(struct A *p){p->held=7;}\n','assignment needs a writable lvalue',2)
    reject_case('tag-is-not-anonymous','struct A {\n    const struct Named {int value;};\n};\n',
                'expected declaration name',2,True)
    (out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    print(f"PASS {len(manifest['objects'])} GCC-linked qualifier/alignment fixtures and "
          f"{len(manifest['rejects'])} fail-closed diagnostics")


if __name__=='__main__':
    main()
