#!/usr/bin/env python3
"""Untimed independent ELF/ABI/build graph proof on a disposable copy."""
import argparse
from pathlib import Path
import hashlib
import json
import os
import shlex
import shutil
from stat import S_IWUSR
import subprocess as sp
import tempfile
import time
from elfcheck import inspect

here=Path(__file__).resolve().parent
p=argparse.ArgumentParser()
mode=p.add_mutually_exclusive_group(required=True)
mode.add_argument('--cozaic',type=Path)
mode.add_argument('--oracle-only',action='store_true')
p.add_argument('--cc',default='cc')
p.add_argument('--ldflags',default='')
p.add_argument('--header',action='store_true',help='test quoted include resolution and header-triggered recompilation')
p.add_argument('--report',type=Path,required=True,help='directory for ELF, Make and runtime evidence')
opts=p.parse_args()
compiler=opts.cc if opts.oracle_only else str(opts.cozaic.resolve())
prefix=shlex.split(compiler)
report=opts.report.resolve()
report.mkdir(exist_ok=True,parents=True)
mans='COZAIC='+compiler
link='LDFLAGS='+opts.ldflags
mix_stdout='84 arithmetic vectors, SysV stack alignment, saved registers, and void calls OK\n'
def run(cwd,args,expect=0,env=None):
    x=sp.run(args,cwd=cwd,stdout=sp.PIPE,stderr=sp.PIPE,text=True,timeout=30,env=env)
    if expect is not None and x.returncode!=expect:
        raise AssertionError(f"{args!r} returned {x.returncode}, needed {expect}\n{x.stdout}\n{x.stderr}")
    return dict(status=x.returncode,stdout=x.stdout,stderr=x.stderr)
def make(cwd,targets):
    return run(cwd,['make','--no-print-directory','-j1',mans,'CC='+opts.cc,link,*targets])
def observe(d, names):
    return {name:(d/'build'/name).stat().st_mtime_ns for name in names}
def newer_than(d,name,old):
    file=d/name
    for _ in range(20):
        file.touch()
        if file.stat().st_mtime_ns > old:return
        time.sleep(.07)
    raise AssertionError("cannot bump fixture mtimes")
def delta(a,b):
    return sorted(x for x in a if a[x]!=b[x])
rec=dict(mode='independent GCC oracle, not candidate' if opts.oracle_only else 'Cozaic under test',
         compiler=compiler,linkFlags=opts.ldflags,header=opts.header)
want='header' if opts.header else None
def copy_fixture(name, dest, *, ignore=None):
    shutil.copytree(here/name, dest, ignore=ignore)
    # The build and edit probes own this copy, even of a read-only checkout.
    for path in (dest, *dest.rglob('*')):
        path.chmod(path.stat().st_mode | S_IWUSR)

with tempfile.TemporaryDirectory(prefix='cozaic-etrel-') as tmp:
    d=Path(tmp)/'work'
    copy_fixture('fixture', d, ignore=shutil.ignore_patterns('build*'))
    goals=['all',*([want] if want else [])]
    rec['cold']=make(d,goals)
    versions=run(d,[*shlex.split(opts.cc),'--version'])
    rec['hostCC']=versions['stdout'].splitlines()[0]
    def validate_mix():
        r=run(d,[str(d/'build/mixed')])
        assert not r['stderr'] and r['stdout']==mix_stdout,r
        return r
    rec['linkedRun']=validate_mix()
    for name in ('core','peer'):
        rec.setdefault('dependencyFiles',{})[name]=(d/'build'/f'{name}.d').read_text()
        s=rec['dependencyFiles'][name]
        lhs,rhs=s.split(':',1)
        assert lhs=='build/'+name+'.o' and rhs.split()==[name+'.c'],s
        obj=d/'build'/f'{name}.o'
        rec.setdefault('elf',{})[name]=inspect(obj,name)
        read=run(d,['readelf','-hSWsr',str(obj.relative_to(d))])
        (report/f'readelf-{name}.txt').write_text(read['stdout'])
        dis=run(d,['objdump','-drw',str(obj.relative_to(d))])
        (report/f'objdump-{name}.txt').write_text(dis['stdout'])
        path=d/'build'/f'{name}-recompiled.o'
        env=None if opts.oracle_only else {**os.environ,'PATH':''}
        run(d,[*prefix,'-c',name+'.c','-o',str(path.relative_to(d))],env=env)
        assert path.read_bytes()==obj.read_bytes(),(name,'output flags/name changed object bytes')
        assert not path.with_suffix('.d').exists(),path
    rec['sameBytesViaCompileOnlyWithEmptyPATH']=not opts.oracle_only
    native=(d/'build/mixed').read_bytes()
    assert native[:4]==b'\x7fELF'
    rec['linkedELFSHA256']=hashlib.sha256(native).hexdigest()
    artifacts=['core.o','peer.o','abi.o','align.o','driver.o','mixed']
    if opts.header:
        artifacts.extend(['header.o','header-driver.o','header-example'])
        r=run(d,[str(d/'build/header-example')]);assert r['stdout']=='11\n',r
        rec['headerFirst']=r
        s=(d/'build/header.d').read_text();assert 'header.c' in s and 'include/value.h' in s,s
        rec['dependencyFiles']['header']=s
    t0=observe(d,artifacts);rec['noop']=make(d,goals);assert delta(t0,observe(d,artifacts))==[],rec['noop']
    with (d/'peer.c').open('a') as f:f.write('\n/* fixture source-edit marker */\n')
    newer_than(d,'peer.c',max(t0.values()))
    rec['afterPeerSourceEdit']=make(d,goals); t1=observe(d,artifacts)
    rec['sourceRebuilt']=delta(t0,t1)
    assert rec['sourceRebuilt']==['mixed','peer.o'],rec['sourceRebuilt']
    rec['afterSourceEditRun']=validate_mix()
    if opts.header:
        (d/'include/value.h').write_text('int qa_seed(void) {\n    return 19;\n}\n')
        newer_than(d,'include/value.h',max(t1.values()))
        rec['afterHeaderEdit']=make(d,goals); t2=observe(d,artifacts)
        rec['headerRebuilt']=delta(t1,t2)
        assert rec['headerRebuilt']==['header-example','header.o'],rec['headerRebuilt']
        r=run(d,[str(d/'build/header-example')]);assert r['stdout']=='19\n',r
        rec['headerSecond']=r
    if not opts.oracle_only:
        copy_fixture('negative', d/'negative')
        for src in sorted((d/'negative').glob('*.c')):
            arg=[*prefix,'-c',str(src.relative_to(d)),'-o','bad.o','-MMD','-MF','bad.d']
            a=run(d,arg,expect=None)
            assert a['status']>0 and (a['stdout']+a['stderr']).strip(),(src,a)
            assert not (d/'bad.o').exists() and not (d/'bad.d').exists(),src
            b=run(d,arg,expect=None)
            assert a==b and not (d/'bad.o').exists() and not (d/'bad.d').exists(),(src,a,b)
            rec.setdefault('negative',{})[src.name]=a
if not opts.oracle_only:
    rec['compilerSHA256']=hashlib.sha256(Path(compiler).read_bytes()).hexdigest()
    payload=json.dumps(rec,indent=2).replace(compiler,Path(compiler).name)
else:
    payload=json.dumps(rec,indent=2)
(report/'results.json').write_text(payload+'\n')
print(json.dumps({'mode':rec['mode'],'84 vectors':True,'external relocations':sum(len(x['relevantCallRelocations']) for x in rec['elf'].values()),'negative':len(rec.get('negative',{})),'source rebuilt':rec['sourceRebuilt'],'header rebuilt':rec.get('headerRebuilt')},indent=2))
