#!/usr/bin/env python3
"""Pinned one-user-root GCC/Make, native and browser corpus."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

p=argparse.ArgumentParser(description=__doc__)
for key in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+key,type=Path,required=True)
p.add_argument('--trace',type=Path,help='optional CLI linked with include_root_trace.c')
a=p.parse_args()
cozaic,old,root,out=map(Path.resolve,(a.compiler,a.baseline,a.reference_root,a.results))
env={**os.environ,'LC_ALL':'C'}
for key in ('CPATH','C_INCLUDE_PATH','CPLUS_INCLUDE_PATH','LIBRARY_PATH','COMPILER_PATH','GCC_EXEC_PREFIX',
            'MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES'):
    env.pop(key,None)

def run(argv,cwd=None,status=0):
    r=subprocess.run(list(map(str,argv)),env=env,cwd=cwd,capture_output=True,timeout=30)
    assert r.returncode==status,(argv,r.returncode,r.stderr,r.stdout[:300])
    return r

gcc=root/'usr/bin/gcc'
target=run([gcc,'-dumpmachine']).stdout.strip().decode()
version=run([gcc,'-dumpfullversion']).stdout.strip().decode()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-nostdinc']
make=root/'usr/bin/make'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1')
local_cc=env.get('CC_LINKER','cc')
out.mkdir(parents=True,exist_ok=True)
manifest=[]
def case_dir(name,files):
    w=out/name
    w.mkdir(exist_ok=True)
    for k,v in files.items():
        h=w/k
        h.parent.mkdir(parents=True,exist_ok=True)
        h.write_bytes(v)
    return w

def tokens(s):
    return re.findall(rb'"[^"\n]*"|[a-zA-Z_]\w*|[0-9]+|\S',re.sub(rb'/\*.*?\*/',b' ',s,flags=re.S))

def diagnostic(message):
    m=re.fullmatch(rb'([^:\n]+):(\d+):(\d+): error: ([^\n]+)\n',message)
    assert m,message
    file,line,col,reason=m.groups()
    return dict(file=file.decode(),line=int(line),column=int(col),reason=reason.decode())

def row(name,files,*,include='inc',deps=None,value=None,oracle=True,error=None,site=None,
        worker_error=None,inline=None):
    opts=[] if include is None else ['-I',include]
    w=case_dir(name,files)
    p=run([cozaic,*opts,'-E','-P','unit.c'],w,status=bool(error))
    x={'name':name,'inputs':list(files)}
    if include is not None:x['includeRoot']=include
    if error:
        assert not p.stdout and error.encode() in p.stderr,(name,p.stderr)
        x['error']=worker_error or diagnostic(p.stderr)
        if site:assert x['error'] == dict(zip(('file','line','column','reason'),(*site,error)))
    else:
        deps=deps or list(files)
        x.update(deps=deps,pp='unit.i')
        (w/x['pp']).write_bytes(p.stdout)
        if oracle:
            g=run([*ref,*opts,'-E','-P','unit.c'],w)
            assert tokens(p.stdout)==tokens(g.stdout),(name,p.stdout[:300],g.stdout[:300])
        if value is not None:
            run([cozaic,*opts,'-c','unit.c','-MMD'],w)
            x['object']='unit.o'
            assert (w/'unit.d').read_bytes()==('unit.o: '+' '.join(deps)+'\n').encode()
            (w/'check.c').write_text(f'int result(void);int main(void){{return result()!={value};}}\n')
            run([local_cc,'check.c','unit.o','-o','app'],w)
            run(['./app'],w)
            if oracle:
                run([*ref,*opts,'-c','unit.c','-o','oracle.o'],w)
                run([local_cc,'check.c','oracle.o','-o','oracle'],w);run(['./oracle'],w)
        if inline:
            twin=case_dir(name+'-inline',{**files,'unit.c':inline})
            assert run([old,'-E','-P','unit.c'],twin).stdout==p.stdout
            if value is not None:
                run([old,'-c','unit.c','-MMD'],twin)
                assert (twin/'unit.o').read_bytes()==(w/'unit.o').read_bytes()
    manifest.append(x)
    return w,x

features=(root/'usr/include/features.h').read_bytes()
assert hashlib.sha256(features).hexdigest()=='6d228e77b88b69f70f9157548b6ec673ffc6b998ce6035fbbee0caddb8442903'
pattern=b'#if defined(_DEFAULT_SOURCE) && !defined(_BSD_SOURCE)\n#define _BSD_SOURCE 1\n'
assert features.count(pattern)==1
edited=features.replace(pattern,pattern.replace(b'_BSD_SOURCE 1',b'_BSD_SOURCE 0'))
assert len(edited)==len(features)
pinned='inc/features.h'
base=b'''#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#define _DEFAULT_SOURCE 1
'''
spell=base+b'''#include <features.h>
#define SPELL_RAW(x) #x
#define SPELL(x) SPELL_RAW(x)
SPELL(__restrict) SPELL(__inline)
'''
_,x=row('real-header-spelling',{'unit.c':spell,pinned:features,'features.h':b'#define LOCAL_FEATURE 23\n'},
        deps=['unit.c',pinned],inline=spell.replace(b'<features.h>',b'"inc/features.h"'))
assert b'"restrict" "inline"' in (out/x['name']/x['pp']).read_bytes()
assert b'only quoted project-local' in run([old,'-E','-P','unit.c'],out/x['name'],status=1).stderr
raw=base+b'''#include <features.h>
#if !defined(__restrict) || !defined(__inline) || defined(LOCAL_FEATURE)
#error wrong selected file
#endif
#if _BSD_SOURCE
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
'''
shadow=b'#define LOCAL_FEATURE 23\n'
for label,data,value in (('owned-first',features,11),('owned-edited',edited,19),('owned-restored',features,11)):
    row(label,{'unit.c':raw,pinned:data,'features.h':shadow},
        deps=['unit.c',pinned],value=value,inline=raw.replace(b'<features.h>',b'"inc/features.h"'))

needs=b'''#include "features.h"
#ifdef LOCAL_FEATURE
int result(void){return LOCAL_FEATURE;}
#else
int result(void){return 5;}
#endif
'''
row('local-absent',{'unit.c':base+needs,pinned:features},value=5,
    inline=base+needs.replace(b'"features.h"',b'"inc/features.h"'))
row('local-now-present',{'unit.c':base+needs,pinned:features,'features.h':shadow},deps=['unit.c','features.h'],value=23)
row('local-absent-again',{'unit.c':base+needs,pinned:features},value=5)
row('present-empty',{'unit.c':base+needs,pinned:features,'features.h':b''},deps=['unit.c','features.h'],value=5)
row('no-config-again',{'unit.c':raw,pinned:features},include=None,
    error='only quoted project-local includes are supported',site=('unit.c',8,10))
row('no-config-local',{'unit.c':needs,'features.h':shadow},include=None,value=23)

names=b'#include "inc/sub/wrap.h"\nint result(void){return FIRST+SECOND;}\n'
row('nested-neighbor',{ 'unit.c':names,'inc/sub/wrap.h':b'#include "peer.h"\n#include <peer.h>\n',
    'inc/sub/peer.h':b'#define FIRST 7\n','inc/peer.h':b'#define SECOND 5\n',
    'peer.h':b'#define WRONG 13\n'},deps=['unit.c','inc/sub/wrap.h','inc/sub/peer.h','inc/peer.h'],value=12)
once=b'#pragma once\nint from_alias(void){return 29;}\n'
dual=b'#include <only.h>\n#include "inc/only.h"\nint result(void){return from_alias();}\n'
row('canonical-once',{'unit.c':dual,'inc/only.h':once},value=29)
mixed=raw.replace(b'<features.h>\n',b'<features.h>\n#include "inc/features.h"\n')
w,_=row('canonical-alias',{ 'unit.c':mixed,pinned:features},value=11)
run([*ref,'-I','inc','-c','unit.c','-MMD','-MF','gcc.d','-MT','unit.o','-o','gcc.o'],w)
assert (w/'gcc.d').read_bytes()==b'unit.o: unit.c inc/features.h inc/features.h\n'
assert (w/'unit.d').read_bytes()==b'unit.o: unit.c inc/features.h\n'
row('inactive',{'unit.c':b'#if 0\n#include <missing.h>\n#endif\nint result(void){return 0;}\n'},value=0)
row('line-comment-tail',{'unit.c':b'#include <x.h> // kept grammar\nint result(void){return V;}\n',
    'inc/x.h':b'#define V 17\n'},value=17)
row('block-comment-tail',{'unit.c':b'#include <x.h> /* still outside this slice */\n','inc/x.h':b''},
    error='invalid angle include path')
row('missing-angle',{'unit.c':b'#include <missing.h>\n'},error='included file was not found',site=('unit.c',1,1))
row('missing-both',{'unit.c':b'#include "missing.h"\n','inc/kept.h':b''},
    error='included file was not found',site=('unit.c',1,1))
row('identity-cycle',{'unit.c':b'#include <x.h>\n','inc/x.h':b'#include "x.h"\n'},
    error='quoted include cycle',site=('inc/x.h',1,1))
for label,d in [('empty-segment','a//b'),('dot','.'),('parent','..'),('absolute','/inc'),
                ('inner-dot','inc/./sub'),('trailing','inc/'),('non-ascii','inç'),('dash','-')]:
    row('bad-root-'+label,{'unit.c':b'int result(void){return 0;}\n'},include=d,
        error='-I requires one nonempty project-relative include directory',
        worker_error={'file':None,'line':1,'column':1,
                      'reason':'-I requires one nonempty project-relative include directory'})
for label,name in [('absolute','/x.h'),('parent','../x.h'),('dot','a/./x.h')]:
    row('bad-header-'+label,{'unit.c':f'#include <{name}>\n'.encode()},
        error='include path must stay within the root source directory')
row('path-overflow',{'unit.c':b'#include <x.h>\n'},include='a'*509,error='include path too long')
row('path-exact',{'unit.c':b'#include <x>\nint result(void){return 17;}\n',
                  'a'*253+'/'+'b'*255+'/x':b''},include='a'*253+'/'+'b'*255,value=17)
w=case_dir('option-errors',{'unit.c':b'int result(void){return 0;}\n',
                           'sub/unit.c':b'int result(void){return 0;}\n'})
for args,msg in [(('-I','inc','-I','inc','unit.c'),'one -I directory'),
                 (('-I','inc','sub/unit.c'),'project-root source leaf'),
                 (('-I','inc','./unit.c'),'project-root source leaf'),
                 (('-I','inc','-x','c','-'),'project-root source leaf')]:
    assert msg.encode() in run([cozaic,'-E','-P',*args],w,status=2).stderr
assert b'include directory is too long' in run([cozaic,'-I','a'*512,'-E','-P','unit.c'],w,status=1).stderr

fill={f'f{i}.h':b'' for i in range(62)}
src=b'#include <only.h>\n'+b''.join(f'#include "{k}"\n'.encode() for k in fill)
full={'inc/only.h':b'#pragma once\n#define KEEP 7\n',**fill}
end=b'int result(void){return KEEP;}\n'
row('full-direct',{'unit.c':src+b'#include <only.h>\n'+end,**full},value=7)
row('full-absent-cached',{'unit.c':src+b'#include "only.h"\n'+end,**full},value=7)
row('full-present',{'unit.c':src+b'#include "only.h"\n'+end,**full,'only.h':b''},
    error='too many included files',site=('unit.c',64,1))
row('full-no-possible-hit',{'unit.c':src+b'#include "other.h"\n'+end,**full},
    error='too many included files',site=('unit.c',64,11))
def pad(s):
    prefix=b'#if 0\n/*'
    suffix=b'*/\n#endif\n'
    n=128*1024-len(s)-len(prefix)-len(suffix)
    return s+prefix+b'x'*n+suffix
big={'inc/big.h':pad(b'#define RAW_FULL 9\n')}
raw_full=pad(b'#include <big.h>\n#include "end.h"\nint result(void){return RAW_FULL;}\n')
row('raw-full-empty',{'unit.c':raw_full,**big,'end.h':b''},value=9)
row('raw-full-present',{'unit.c':raw_full,**big,'end.h':b'\n','inc/end.h':b''},
    error='exceeds input capacity',
    worker_error={'file':'unit.c','line':2,'column':1,'reason':'source capacity exceeded: end.h'})

for stem,path,source,pos,reason in (
    ('stdint','inc/stdint.h',b'#include <stdint.h>\n',('inc/bits/alltypes.h',6,20),
     'macro value must be a single integer or identifier token, or empty'),
    ('limits','inc/limits.h',b'#include <limits.h>\n',None,'invalid angle include path')):
    w,x=row(stem,{'unit.c':source,pinned:features,path:(root/'usr/include'/Path(path).name).read_bytes(),
       'inc/bits/alltypes.h':(root/'usr/include/bits/alltypes.h').read_bytes()},error=reason,site=pos)
    if stem=='limits':assert (x['error']['file'],x['error']['line'])==('inc/limits.h',6)

# Real provider errors are not absence. Keep outputs published on an
# earlier successful call even though a valid fallback is also supplied.
for kind,header in (('nonregular','candidate.h'),('nofollow','candidate.h'),('not-directory','dir/candidate.h')):
    w=case_dir('provider-'+kind,{'unit.c':b'int result(void){return 17;}\n',
              'inc/'+header:b'#define WHAT 29\n','inside.h':b'#define WHAT 23\n'})
    run([cozaic,'-Iinc','-c','unit.c','-MMD'],w)
    keep=[(w/k).read_bytes() for k in ('unit.o','unit.d')]
    if kind=='nonregular':(w/header).mkdir(exist_ok=True)
    elif kind=='nofollow':(w/header).symlink_to('inside.h')
    else:(w/'dir').write_text('ordinary file')
    (w/'unit.c').write_text(f'#include "{header}"\nint result(void){{return WHAT;}}\n')
    why=run([cozaic,'-Iinc','-c','unit.c','-MMD'],w,status=1).stderr
    assert b'open local source' in why or b'not a regular file' in why,why
    assert [(w/k).read_bytes() for k in ('unit.o','unit.d')]==keep

def make_pair(tag,selected,mkdir_files):
    with tempfile.TemporaryDirectory(prefix='cozaic-include-make-') as d:
        dest=Path(d)
        files={**mkdir_files,'selected.c':selected,
          'other.c':b'int other(void){return 23;}\n',
          'driver.c': b'int result(void),other(void);int main(int n,char**v){(void)v;return other()!=23||result()!=(n==2?19:11);}\n',
          'Makefile':b'''app: selected.o other.o
	$(LINKER) driver.c $^ -o $@
%.o: %.c
	$(COMPILER) -I inc -MMD -MF $(@:.o=.d) -MT $@ -c $< -o $@
-include selected.d other.d
'''}
        for name,content in files.items():
            k=dest/name
            k.parent.mkdir(parents=True,exist_ok=True)
            k.write_bytes(content);os.utime(k,(1700000000,)*2)
        for label,compiler in [('cozaic',[cozaic]),('gcc',ref)]:
            for key in ('app','selected.o','selected.d','other.o','other.d'):
                (dest/key).unlink(missing_ok=True)
            if tag=='discovery':(dest/'features.h').unlink(missing_ok=True)
            (dest/pinned).write_bytes(features);os.utime(dest/pinned,(1700000000,)*2)
            cmd=[make,'-rR','--no-print-directory','app','LINKER='+local_cc,'COMPILER='+shlex.join(map(str,compiler))]
            run(cmd,dest);run(['./app'],dest);run([*cmd,'-q'],dest)
            assert (dest/'selected.d').read_bytes()==b'selected.o: selected.c inc/features.h\n'
            for key in ('app','selected.o','other.o'):
                os.utime(dest/key,(1700000001,)*2)
            held=(dest/'other.o').read_bytes()
            if tag=='discovery':
                # Make is not a file-existence watcher of unlisted paths.
                (dest/'features.h').write_bytes(b'#define _BSD_SOURCE 0\n')
                run([*cmd,'-q'],dest);assert b'up to date' in run(cmd,dest).stdout
                run(['./app'],dest);run([*cmd,'-W','selected.c'],dest);run(['./app','edit'],dest)
                assert (dest/'selected.d').read_bytes()==b'selected.o: selected.c features.h\n'
            else:
                (dest/pinned).write_bytes(edited);os.utime(dest/pinned,(1700000002,)*2)
                run([*cmd,'-q'],dest,status=1);run(cmd,dest);run(['./app','edit'],dest)
                assert (dest/'selected.d').read_bytes()==b'selected.o: selected.c inc/features.h\n'
            run([*cmd,'-q'],dest)
            assert (dest/'other.o').read_bytes()==held
            assert (dest/'other.o').stat().st_mtime_ns==1700000001*10**9

make_pair('edit',raw,{pinned:features,'features.h':shadow})
make_pair('discovery',base+b'''#include "features.h"
#if _BSD_SOURCE
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
''',{pinned:features})

if a.trace:
    trace=a.trace.resolve()
    for name,opened,miss,feeds,ok in (
        ('canonical-once',['unit.c','inc','only.h'],0,2,True),
        ('missing-both',['unit.c','missing.h','inc','missing.h'],2,1,False),
        ('full-absent-cached',['only.h'],1,64,True),('full-present',['only.h'],0,64,False),
        ('full-no-possible-hit',[],0,64,False)):
        r=run([trace,'-Iinc','-E','-P','unit.c'],out/name,status=not ok)
        lines=r.stderr.decode().splitlines()
        attempts=[s.split(' ',2)[1] for s in lines if s.startswith('open ')]
        if name.startswith('full'):
            # All paths below the cap are common; examine only the offers
            # after the last ordinary File admission.
            i=max(i for i,s in enumerate(lines) if s.startswith('feed '))
            attempts=[s.split(' ',2)[1] for s in lines[i+1:] if s.startswith('open ')]
        assert attempts==opened,(name,attempts)
        assert lines.count('miss')==miss and sum(s.startswith('feed ') for s in lines)==feeds
(out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
print(f'PASS {len(manifest)} explicit include-root cases, pinned GCC16.2/Make4.4.1, ownership and no-op/discovery')
