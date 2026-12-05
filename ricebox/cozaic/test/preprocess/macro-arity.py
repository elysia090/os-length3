#!/usr/bin/env python3
"""Check 127 macro parameters and sparse, quoted and pasted argument uses."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def define(name, names, body):
    return f'#define {name}({",".join(names)}) {body}\n'


def invoke(name, values):
    return f'{name}({",".join(values)})'


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--compiler', type=Path, required=True)
    p.add_argument('--baseline', type=Path)
    p.add_argument('--results', type=Path, required=True)
    p.add_argument('--cc', default=os.environ.get('CC','cc'))
    o = p.parse_args()
    compiler, root = o.compiler.resolve(), o.results.resolve()
    root.mkdir(parents=True, exist_ok=True)
    gcc = shlex.split(o.cc)
    baseline = o.baseline.resolve() if o.baseline else None
    manifest = dict(objects=[],preprocessed=[],rejects=[])

    def run(*args, status=0):
        result = subprocess.run(args, cwd=root, env=dict(os.environ, LC_ALL='C'),
                                timeout=45, capture_output=True)
        assert result.returncode == status,(args, result.returncode, result.stdout, result.stderr)
        return result.stdout, result.stderr

    def fixture(name, text):
        source = name + '.c'
        (root / source).write_bytes(text.encode())
        return source, dict(name=name,root=source,files=[[source,text]],dependencies=[source])

    def pp_tokens(content):
        # The generated cases use identifiers, decimal numbers, simple
        # strings and individual punctuation; spacing outside tokens may differ.
        return re.findall(rb'"(?:[^"\\]|\\.)*"|[A-Za-z_][A-Za-z_0-9]*|[0-9]+|[^\s]',content)

    def preprocess(name, text, *, unchanged=False):
        source, entry = fixture(name,text)
        actual, error = run(compiler,'-E','-P',source)
        reference, diagnostic = run(*gcc,'-std=c17','-pedantic-errors','-E','-P',source)
        assert not error and not diagnostic
        assert pp_tokens(actual)==pp_tokens(reference),(name,actual,reference)
        if baseline and unchanged:
            assert run(baseline,'-E','-P',source)==(actual,error)
        manifest['preprocessed'].append(dict(entry, text=actual.decode(),offsets=[],locations=[]))

    for count in (0,1,8,9,16,31,32,33,63,64,65,95,96,97,126,127):
        names = [f'a{i}' for i in range(count)]
        values = [str(100+i) for i in range(count)]
        preprocess(f'dense-{count}',define('F',names,' '.join(reversed(names)))+
                   invoke('F',values)+'\n',unchanged=count<=8)

    names = [f'a{i}' for i in range(127)]
    values = [str(100+i) for i in range(127)]
    values[126]='SHARED'
    values[63]='LEFT'
    values[97]='RIGHT'
    values[64]=''
    fixed = define('MODE',names,'#a126 a126 ## Tail a126 a63 ## a64 ## a97')+invoke('MODE',values)+'\n'
    variadic = define('MODE',names+['...'],'#a126 a126 ## Tail a126 #__VA_ARGS__ __VA_ARGS__')
    preprocess('three-demands', '#define SHARED 47\n'+fixed)
    preprocess('wide-variadic', '#define SHARED 47\n'+variadic+
               invoke('MODE',values+['SHARED','(4,5)'])+'\n'+invoke('MODE',values+[''])+'\n')
    preprocess('wide-joins', '#define PREFIX 19\n'+define('MOVE',names,'a126 a0 a63')+
               '#undef PREFIX\n'+define('MOVE',names,'a126 a0 a63')+
               'MOVE(\\\r\n'+',\n'.join(values)+')\n')
    preprocess('unused-arguments', '#define PAIR(x,y) x\n'+define('KEEP',names,'a126')+
               invoke('KEEP',['PAIR(value)' if i!=126 else '113' for i in range(127)])+'\n')

    data = ['1' for _ in names]
    for i, value in zip((0,7,31,63,95,126),(17,23,41,82,111,299)):
        data[i]=str(value)
    obj_source = '#define OBSOLETE 1 + 2 + 3\n'+define('PICK',names,'(a0+a7+a31+a63+a95+a126)')+'''
#undef OBSOLETE
#define INCREMENT(x) ((x)+1)
unsigned int value(void){return INCREMENT('''+invoke('PICK',data)+''');}
'''
    source, entry = fixture('wide-object',obj_source)
    run(compiler,'-MD','-c',source,'-o','wide-object.o')
    assert (root/'wide-object.d').read_text()=='wide-object.o: wide-object.c\n'
    run(*gcc,'-std=c17','-pedantic-errors','-c',source,'-o','gcc.o')
    oracle='unsigned value(void); int main(void){return value() != 574u;}\n'
    (root/'oracle.c').write_text(oracle)
    for obj in ('wide-object.o','gcc.o'):
        run(*gcc,'oracle.c',obj,'-o','verify')
        run(root/'verify')
    manifest['objects'].append(dict(entry,object='wide-object.o'))

    for name, text, reason in [
        ('parameter-limit',define('F',names+['last'],'1'),
         'function macro admits at most 127 named parameters'),
        ('argument-limit',define('F',names,'a0')+invoke('F',['1']*128)+'\n',
         'too many function macro arguments'),
        ('missing-pack',define('F',names+['...'],'a0')+invoke('F',['1']*127)+'\n',
         'C11 variadic macro requires an explicit variable argument'),
        ('duplicate-late',define('F',names[:-1]+[names[0]],'a0'),
         'duplicate function macro parameter'),
    ]:
        source, entry=fixture(name,text)
        (root/'keep.o').write_bytes(b'old object\n')
        (root/'keep.d').write_bytes(b'old dependency\n')
        _, diag = run(compiler,'-MD','-c',source,'-o','keep.o',status=1)
        m = re.fullmatch(rb'(.+?):([0-9]+):([0-9]+): error: ([^\n]+)\n',diag)
        assert m and m[4].decode()==reason,(name,diag)
        assert (root/'keep.o').read_bytes()==b'old object\n'
        assert (root/'keep.d').read_bytes()==b'old dependency\n'
        manifest['rejects'].append(dict(entry,diagnostic=dict(file=m[1].decode(),line=int(m[2]),
                                                            column=int(m[3]),reason=reason)))
    if baseline:
        _, diag = run(baseline,'-E','-P','dense-9.c',status=1)
        assert b'at most eight named parameters' in diag

    (root/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    print(f'PASS {len(manifest["preprocessed"])} GCC token comparisons, linked 127-argument object, '
          f'{len(manifest["rejects"])} diagnostics with retained output')


if __name__=='__main__':
    main()
