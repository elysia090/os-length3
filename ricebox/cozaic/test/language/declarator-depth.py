#!/usr/bin/env python3
"""Compare grouped C17 declarators with GCC and keep their bounds separate."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def grouped(shape, count):
    return '('*count+shape+')'*count


def direct(count):
    return f'''static int {grouped("twice",count)}(int x){{return x*2;}}
int main(void){{return twice(7)!=14;}}
'''


def pointer_chain():
    yield 'int root=23;'
    for i in range(1,13):
        shape='*'*i+f'p{i}'
        if i==12:
            shape=grouped(shape,63)
        yield f'int {shape}=&'+('root' if i==1 else f'p{i-1}')+';'


def prototype(depth):
    ty='int'
    for _ in range(depth):
        ty=f'int (*)({ty})'
    return f'typedef int (*Nested)({ty});\nint main(void){{return sizeof(Nested)!=sizeof(void *);}}\n'


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--compiler',type=Path,required=True)
    parser.add_argument('--baseline',type=Path)
    parser.add_argument('--results',type=Path,required=True)
    parser.add_argument('--cc',default=os.environ.get('CC','cc'))
    o=parser.parse_args()
    out, compiler=o.results.resolve(),o.compiler.resolve()
    baseline=o.baseline.resolve() if o.baseline else None
    cc=shlex.split(o.cc)
    out.mkdir(parents=True,exist_ok=True)
    manifest=dict(objects=[],preprocessed=[],rejects=[])

    def execute(*argv,status=0):
        r=subprocess.run(argv,cwd=out,capture_output=True,timeout=40,env=dict(os.environ,LC_ALL='C'))
        assert r.returncode==status,(argv,r.returncode,r.stdout,r.stderr)
        return r.stderr

    def source(name,text):
        path=name+'.c'
        (out/path).write_text(text)
        return path,dict(name=name,root=path,files=[[path,text]],dependencies=[path])

    def object_case(name,text,old='same'):
        path, test=source(name,text)
        obj=name+'.o'
        execute(compiler,'-MD','-c',path,'-o',obj)
        assert (out/(name+'.d')).read_text()==f'{obj}: {path}\n'
        execute(*cc,'-std=c17','-pedantic-errors',path,'-o','gcc-out')
        execute(out/'gcc-out')
        execute(*cc,obj,'-o','cozaic-out')
        execute(out/'cozaic-out')
        if baseline:
            if old=='same':
                execute(baseline,'-c',path,'-o','before.o')
                assert (out/'before.o').read_bytes()==(out/obj).read_bytes()
            else:
                diagnostic=execute(baseline,'-c',path,'-o','before.o',status=1)
                assert diagnostic.endswith(b'error: declarator nesting too deep\n'),diagnostic
        manifest['objects'].append(dict(test,object=obj))

    def reject_case(name,text,reason,column,preserve=False):
        path, test=source(name,text)
        (out/'keep.o').write_bytes(b'old object\n')
        (out/'keep.d').write_bytes(b'old depfile\n')
        error=execute(compiler,'-MD','-c',path,'-o','keep.o',status=1)
        match=re.fullmatch(rb'([^:\n]+):1:(\d+): error: ([^\n]+)\n',error)
        assert match and (match[1].decode(),int(match[2]),match[3].decode())==(path,column,reason),error
        assert (out/'keep.o').read_bytes()==b'old object\n' and (out/'keep.d').read_bytes()==b'old depfile\n'
        if baseline and preserve:
            assert error==execute(baseline,'-MD','-c',path,'-o','keep.o',status=1)
        manifest['rejects'].append(dict(test,diagnostic=dict(file=path,line=1,column=column,reason=reason)))

    for count in (1,8,47,63,95):
        object_case(f'function-{count}',direct(count),'same' if count<48 else 'depth')

    object_case('pointer-12-groups-63','int main(void){\n'+'\n'.join(pointer_chain())
                +'\nreturn '+'*'*12+'p12!=23;\n}\n','depth')

    object_case('abstract-63',f'''typedef long Count;
int main(void){{return sizeof(Count {grouped("*",63)}[3])!=sizeof(void*);}}
''','depth')

    object_case('callbacks-and-arrays','''static int add(int x){return x+11;}
static int sub(int x){return x-7;}
int main(void){
    int (*table[2])(int)={add,sub};
    int (*(*view)[2])(int)=&table;
    return (*view)[0](6)!=17 || (*view)[1](17)!=10;
}
''')

    object_case('vla-formal',f'''static int cell(int n,int (*{grouped("matrix",63)})[n]){{
    return (int)sizeof *matrix+(*matrix)[n-1];
}}
int main(void){{int a[3]={{3,6,9}};return cell(3,&a)!=(int)sizeof a+9;}}
''','depth')

    object_case('nested-prototypes',prototype(93),'depth')

    reject_case('groups-over-limit','int '+grouped('leaf',96)+';\n','declarator nesting too deep',101)
    reject_case('missing-close','int (((slot));\n','expected ) after nested declarator',14,True)
    init_head='int floor'+'[1]'*49+'='
    reject_case('initializer-bound',init_head+'{'*49+'3'+'}'*49+';\n',
                'initializer nesting too deep',len(init_head)+49,False)

    (out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    print(f"PASS {len(manifest['objects'])} GCC-linked fixtures, "
          f"{len(manifest['rejects'])} fail-closed declarator/initializer diagnostics")


if __name__=='__main__':
    main()
