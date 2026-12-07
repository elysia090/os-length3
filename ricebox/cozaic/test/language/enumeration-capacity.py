#!/usr/bin/env python3
"""Check C17 file-scope enum capacity, collision wrap and Worker reuse."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess


def folded_hash(spelling):
    h=2166136261
    for byte in spelling.encode('ascii'):
        h=((h^byte)*16777619)&0xffffffff
    return (h^(h>>16))|0x80000000


def collisions():
    names=[]
    for i in range(50000):
        name=f'Wrap{i}'
        if folded_hash(name)%2048==2047:
            names.append(name)
            if len(names)==5:
                return names
    raise AssertionError('need five distinct spellings at the wraparound start')


def declarations(rows):
    return 'enum Full {\n    '+',\n    '.join(rows)+'\n};\n'


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--compiler',type=Path,required=True)
    p.add_argument('--baseline',type=Path)
    p.add_argument('--results',type=Path,required=True)
    p.add_argument('--cc',default=os.environ.get('CC','cc'))
    a=p.parse_args()
    output, compiler=a.results.resolve(),a.compiler.resolve()
    baseline=a.baseline.resolve() if a.baseline else None
    cc=shlex.split(a.cc)
    output.mkdir(parents=True,exist_ok=True)
    evidence=dict(objects=[],preprocessed=[],rejects=[])

    def run(*command,status=0):
        r=subprocess.run(command,cwd=output,capture_output=True,timeout=40,env=dict(os.environ,LC_ALL='C'))
        assert r.returncode==status,(command,r.returncode,r.stdout,r.stderr)
        return r.stderr

    def source(name,text):
        path=name+'.c'
        (output/path).write_text(text)
        return path,dict(name=name,root=path,files=[[path,text]],dependencies=[path])

    def object_case(name,text,unchanged=False):
        path,entry=source(name,text)
        obj=name+'.o'
        run(compiler,'-MD','-c',path,'-o',obj)
        assert (output/(name+'.d')).read_text()==f'{obj}: {path}\n'
        run(*cc,'-std=c17','-pedantic-errors',path,'-o','gcc-out')
        run(output/'gcc-out')
        run(*cc,obj,'-o','cozaic-out')
        run(output/'cozaic-out')
        if baseline:
            if unchanged:
                run(baseline,'-c',path,'-o','old.o')
                assert (output/'old.o').read_bytes()==(output/obj).read_bytes()
            else:
                prior=run(baseline,'-c',path,'-o','old.o',status=1)
                assert prior.endswith(b'error: too many enumerators\n'),prior
        evidence['objects'].append(dict(entry,object=obj))

    def reject_case(name,text,line,reason,gcc_status):
        path,entry=source(name,text)
        (output/'keep.o').write_bytes(b'old object\n')
        (output/'keep.d').write_bytes(b'old depfile\n')
        err=run(compiler,'-MD','-c',path,'-o','keep.o',status=1)
        match=re.fullmatch(rb'([^:\n]+):(\d+):5: error: ([^\n]+)\n',err)
        assert match and (match[1].decode(),int(match[2]),match[3].decode())==(path,line,reason),err
        assert (output/'keep.o').read_bytes()==b'old object\n' and (output/'keep.d').read_bytes()==b'old depfile\n'
        run(*cc,'-std=c17','-pedantic-errors','-c',path,'-o','reference.o',status=gcc_status)
        evidence['rejects'].append(dict(entry,diagnostic=dict(file=path,line=line,column=5,reason=reason)))

    wrap=collisions()
    for count in (384,385,1023):
        keys=wrap[:3]+[f'Value{i:04d}' for i in range(3,count)]
        entries=[keys[0]+'=-512',*keys[1:]]
        body=declarations(entries)
        body+='static const int observed[]={'+','.join(keys)+'};\n'
        body+=f'''int main(void){{
    for(int i=0;i<{count};i++) if(observed[i]!=i-512) return 1;
    return 0;
}}
'''
        object_case(f'file-{count}',body,count==384)

    object_case('scope-values','''enum Low { low0=-14, low1, low2 };
enum High { high0=14, high1=low2+32 };
typedef enum Low Low;
int main(void){
    enum { low1=92 };
    Low v=low1;
    { enum { high1=-1 }; if(high1!=-1) return 2; }
    return v!=92 || high1!=20 || low2!=-12;
}
''',True)
    # Chromium repeats the last accepted input after both rejected runs.
    object_case('collision-reuse',declarations([wrap[3]+'=11',wrap[1]+'=29',wrap[4]+'=50'])
                +f'int main(void){{return {wrap[1]}+{wrap[4]}!=79;}}\n',True)

    full=wrap[:3]+[f'Value{i:04d}' for i in range(3,1023)]
    reject_case('enum-overflow',declarations([*full,'Extra']),1025,'too many enumerators',0)
    reject_case('enum-duplicate',declarations([*full,wrap[1]]),1025,
                'enumerator conflicts with an ordinary declaration',1)
    (output/'manifest.json').write_text(json.dumps(evidence,indent=2)+'\n')
    print(f"PASS {len(evidence['objects'])} GCC-linked fixtures and {len(evidence['rejects'])} "
          "fail-closed enum diagnostics, including 1023 file-scope enumerators")


if __name__=='__main__':
    main()
