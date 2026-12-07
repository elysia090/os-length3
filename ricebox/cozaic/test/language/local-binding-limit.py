#!/usr/bin/env python3
"""Check C17 block binding capacity, lexical shadowing and reuse across bodies."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def bindings(count):
    return ''.join(f'    int v{i}={i+1};\n' for i in range(count))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--compiler', type=Path, required=True)
    parser.add_argument('--baseline', type=Path)
    parser.add_argument('--results', type=Path, required=True)
    parser.add_argument('--cc', default=os.environ.get('CC','cc'))
    args = parser.parse_args()
    out, compiler = args.results.resolve(), args.compiler.resolve()
    baseline = args.baseline.resolve() if args.baseline else None
    out.mkdir(parents=True, exist_ok=True)
    cc = shlex.split(args.cc)
    manifest = dict(objects=[],preprocessed=[],rejects=[])

    def execute(*command, status=0):
        p = subprocess.run(command, cwd=out, capture_output=True, timeout=40,
                           env=dict(os.environ,LC_ALL='C'))
        assert p.returncode == status,(command,p.returncode,p.stdout,p.stderr)
        return p.stderr

    def put(name, text):
        path = name+'.c'
        (out/path).write_text(text)
        return path, dict(name=name,root=path,files=[[path,text]],dependencies=[path])

    def object_case(name,text,unchanged=False):
        source, entry=put(name,text)
        execute(compiler,'-MD','-c',source,'-o',name+'.o')
        expected=f'{name}.o: {source}\n'
        assert (out/(name+'.d')).read_text()==expected
        execute(*cc,'-std=c17','-pedantic-errors',source,'-o','gcc-out')
        execute(out/'gcc-out')
        execute(*cc,name+'.o','-o','cozaic-out')
        execute(out/'cozaic-out')
        if baseline and unchanged:
            execute(baseline,'-MD','-c',source,'-o','baseline.o')
            assert (out/'baseline.o').read_bytes()==(out/(name+'.o')).read_bytes()
        manifest['objects'].append(dict(entry,object=name+'.o'))

    for count in (7,8,96,97,511):
        body = bindings(count)
        value = f'(v0+v{count-1})'
        object_case(f'block-{count}','int main(void){\n'+body+f'return {value}!={count+1};\n}}\n',
                    unchanged=count<=96)

    params = ','.join(f'int p{i}' for i in range(127))
    values = ','.join(str(i) for i in range(127))
    text = f'int full({params}){{\n'+bindings(508)+'''
    typedef int Tail;
    enum { tail_bias=23 };
    Tail tail = v507+tail_bias;
    v507 = tail + p0 + p126;
    return v507+v0;
}
'''+ f'int main(void){{return full({values})!=658;}}\n'
    object_case('parameters-and-bindings',text)

    object_case('shadow-and-reuse','int main(void){\n'+bindings(510)+'''
    { int v509 = 700; if (++v509 != 701) return 1; }
    { enum { v509=52 }; if (v509 != 52) return 2; }
    { typedef int v509; if (sizeof(v509) != sizeof(int)) return 3; }
    return v509 != 510 || v508 != 509;
}
''')

    guard = ','.join(f'int w{i}' for i in range(8))+',int shared'
    stale = 'int shared = 91;\n'
    stale += f'static int phase0({guard}){{return shared+w0;}}\n'
    for i in range(1,67):
        stale += f'static int phase{i}(void){{\n'+bindings(8)+'return shared+v7;}\n'
    stale += 'int main(void){\nif(phase0(1,2,3,4,5,6,7,8,7)!=8) return 1;\n'
    stale += ''.join(f'if(phase{i}()!=99)return {i};\n' for i in range(1,67))
    stale += 'return 0;\n}\n'
    object_case('body-reuse',stale,unchanged=True)

    def reject_case(name,text,reason,line,column):
        source, entry=put(name,text)
        (out/'keep.o').write_bytes(b'old object\n')
        (out/'keep.d').write_bytes(b'old depfile\n')
        err=execute(compiler,'-MD','-c',source,'-o','keep.o',status=1)
        match=re.fullmatch(rb'(.+?):([0-9]+):([0-9]+): error: ([^\n]+)\n',err)
        assert match and match[1].decode()==source and match[4].decode()==reason,err
        assert (int(match[2]),int(match[3]))==(line,column),err
        assert (out/'keep.o').read_bytes()==b'old object\n' and (out/'keep.d').read_bytes()==b'old depfile\n'
        manifest['rejects'].append(dict(entry,diagnostic=dict(file=source,line=line,column=column,
                                                              reason=reason)))

    reject_case('binding-limit','int f(void){\n'+bindings(512)+'return v0;}\n',
                'too many live variables',513,9)
    # The same Worker replays body-reuse after this body has bound nine
    # formals, acquired the local index, and failed during expression analysis.
    reject_case('failed-body',f'int bad({guard}){{\n    return unknown_name;\n}}\n',
                'unknown variable',2,12)
    if baseline:
        assert b'too many live variables' in execute(baseline,'-c','block-97.c',status=1)

    (out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    print('PASS 8 GCC-linked fixtures, 511 block bindings and 127 formals, '
          'lexical restoration, body reuse and 2 fail-closed diagnostics')


if __name__=='__main__':
    main()
