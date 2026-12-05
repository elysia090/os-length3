#!/usr/bin/env python3
"""Check nested C17 scopes independently of initializer and expression depth."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def simple(depth):
    return 'int main(void){\n'+'{\n'*(depth-1)+'return 0;\n'+'}\n'*depth


def lexical(depth):
    lines=['int main(void){','int total=0, shadow=5;']
    for value in range(1,depth):
        lines += ['{',f'int shadow={value};']
    lines += ['total+=shadow;','}']*(depth-1)
    lines += [f'return total!={sum(range(1,depth))} || shadow!=5;','}']
    return '\n'.join(lines)+'\n'


def mixed(depth, dimension):
    dims='[1]'*dimension
    value='{'*dimension+'7'+'}'*dimension
    read='[0]'*dimension
    return ('int main(void){\n'+'{\n'*(depth-1)+f'int value{dims}={value};\n'
            +f'return value{read}!=7;\n'+'}\n'*depth)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--compiler',type=Path,required=True)
    p.add_argument('--baseline',type=Path)
    p.add_argument('--results',type=Path,required=True)
    p.add_argument('--cc',default=os.environ.get('CC','cc'))
    a=p.parse_args()
    out, compiler=a.results.resolve(),a.compiler.resolve()
    baseline=a.baseline.resolve() if a.baseline else None
    cc=shlex.split(a.cc)
    out.mkdir(parents=True,exist_ok=True)
    tests=dict(objects=[],preprocessed=[],rejects=[])

    def run(*argv,status=0):
        r=subprocess.run(argv,cwd=out,capture_output=True,timeout=40,env=dict(os.environ,LC_ALL='C'))
        assert r.returncode==status,(argv,r.returncode,r.stdout,r.stderr)
        return r.stderr

    def source(name,text):
        path=name+'.c'
        (out/path).write_text(text)
        return path,dict(name=name,root=path,files=[[path,text]],dependencies=[path])

    def object_case(name,text,old='same'):
        path,entry=source(name,text)
        obj=name+'.o'
        run(compiler,'-MD','-c',path,'-o',obj)
        assert (out/(name+'.d')).read_text()==f'{obj}: {path}\n'
        run(*cc,'-std=c17','-pedantic-errors',path,'-o','gcc-out')
        run(out/'gcc-out')
        run(*cc,obj,'-o','cozaic-out')
        run(out/'cozaic-out')
        if baseline:
            if old=='same':
                run(baseline,'-c',path,'-o','old.o')
                assert (out/'old.o').read_bytes()==(out/obj).read_bytes()
            else:
                err=run(baseline,'-c',path,'-o','old.o',status=1)
                assert err.endswith(f'error: {old}\n'.encode()),err
        tests['objects'].append(dict(entry,object=obj))

    def reject_case(name,text,line,column,reason,gcc_status):
        path,entry=source(name,text)
        (out/'keep.o').write_bytes(b'old object\n')
        (out/'keep.d').write_bytes(b'old depfile\n')
        err=run(compiler,'-MD','-c',path,'-o','keep.o',status=1)
        match=re.fullmatch(rb'([^:\n]+):(\d+):(\d+): error: ([^\n]+)\n',err)
        assert match and (match[1].decode(),int(match[2]),int(match[3]),match[4].decode())==(
            path,line,column,reason),err
        assert (out/'keep.o').read_bytes()==b'old object\n' and (out/'keep.d').read_bytes()==b'old depfile\n'
        run(*cc,'-std=c17','-pedantic-errors','-c',path,'-o','reference.o',status=gcc_status)
        tests['rejects'].append(dict(entry,diagnostic=dict(file=path,line=line,column=column,reason=reason)))

    object_case('blocks-8',simple(8))
    object_case('blocks-95',simple(95))
    object_case('blocks-127',simple(127),'block nesting too deep')
    object_case('initializers-and-blocks',mixed(81,42),'block nesting too deep')
    loops='while(total==0)\n'*126
    object_case('control-depth','int main(void){\nint total=0;\n'+loops+
                'total=17;\nreturn total!=17;\n}\n','statement nesting too deep')
    to_vla='int main(void){\nint result=0;\n'+'{\n'*115
    to_vla+='int n=3; int a[n]; a[2]=43; result=a[2]; goto done;\n'+'}\n'*115
    to_vla+='done: return result!=43;\n}\n'
    object_case('deep-vla-goto',to_vla,'block nesting too deep')
    # This is also the same-Worker recovery output after the over-budget body.
    object_case('lexical-127',lexical(127),'block nesting too deep')
    reject_case('blocks-over-limit',simple(128),129,1,'statement nesting too deep',0)
    reject_case('unclosed-body','int f(void){\n{return 0;}\n',3,1,'unclosed function body',1)

    (out/'manifest.json').write_text(json.dumps(tests,indent=2)+'\n')
    print(f"PASS {len(tests['objects'])} GCC-linked fixtures and {len(tests['rejects'])} "
          "fail-closed diagnostics, including 127 lexical blocks")


if __name__=='__main__':
    main()
