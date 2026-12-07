#!/usr/bin/env python3
"""Audit then independently link supplied core.o + peer.o, including browser outputs."""
from pathlib import Path
from argparse import ArgumentParser
import json,hashlib,shlex,subprocess,tempfile
from elfcheck import inspect

home=Path(__file__).resolve().parent
p=ArgumentParser()
p.add_argument('--objects',type=Path,required=True)
p.add_argument('--reference-objects',type=Path,help='optional native compiler outputs; requires byte-identical object per input')
p.add_argument('--report',type=Path,required=True)
p.add_argument('--cc',default='cc')
p.add_argument('--ldflags',default='')
opts=p.parse_args()
d=opts.objects.resolve();out=opts.report.resolve();out.mkdir(exist_ok=True,parents=True)
def run(argv):
    r=subprocess.run(argv,capture_output=True,text=True,timeout=30)
    if r.returncode: raise RuntimeError(f"{shlex.join(map(str,argv))}: {r.returncode}\n{r.stdout}\n{r.stderr}")
    return r.stdout,r.stderr
c=shlex.split(opts.cc);f=home/'fixture'
audits={}
for name in ('core','peer'):
    obj=d/f'{name}.o'
    audits[name]=inspect(obj,name)
    for tool,flag in [('readelf','-hSWsr'),('objdump','-drw')]:
        text,_=run([tool,flag,obj])
        # Remove private host path, retaining all disassembly and ELF information.
        (out/f'{tool}-{name}.txt').write_text(text.replace(str(obj),obj.name))
    if opts.reference_objects:
        other=opts.reference_objects/f'{name}.o'
        assert obj.read_bytes()==other.read_bytes(), name
with tempfile.TemporaryDirectory(prefix='link-supplied-',dir=None) as tmp:
    ex=Path(tmp)/'mixed'
    _,link_stderr=run([*c,'-std=c17','-O2','-Wall','-Wextra','-Werror',*shlex.split(opts.ldflags),f/'driver.c',f/'abi.c',f/'align.S',d/'core.o',d/'peer.o','-o',ex])
    stdout,stderr=run([ex])
    assert stdout=='84 arithmetic vectors, SysV stack alignment, saved registers, and void calls OK\n',stdout
    assert not stderr,stderr
    assert ex.read_bytes()[:4]==b'\x7fELF'
    etype=int.from_bytes(ex.read_bytes()[16:18],'little')
    assert etype in (2,3)
    meta=hashlib.sha256(ex.read_bytes()).hexdigest()
report=dict(objects=audits,referenceObjectsByteIdentical=bool(opts.reference_objects),
            fixtureSHA256={name:hashlib.sha256((f/name).read_bytes()).hexdigest() for name in ('core.c','peer.c','driver.c','abi.c','align.S')},
            linkExecutable=dict(type='ET_DYN (PIE)' if etype==3 else 'ET_EXEC',sha256=meta,stderr=link_stderr),
            run=dict(stdout=stdout,stderr=stderr,status=0))
(out/'results.json').write_text(json.dumps(report,indent=2)+'\n')
print(stdout.strip(),f"; {sum(len(x['relevantCallRelocations']) for x in audits.values())} expected PLT32 -4 relocations")
