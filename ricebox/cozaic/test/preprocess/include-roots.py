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
p.add_argument('--trace',type=Path,help='optional CLI linked with include-root-trace.c')
p.add_argument('--tail-baseline',type=Path,help='C2-I compiler before same-line block tails')
a=p.parse_args()
cozaic,old,root,out=map(Path.resolve,(a.compiler,a.baseline,a.reference_root,a.results))
tail_old=a.tail_baseline.resolve() if a.tail_baseline else None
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
        worker_error=None,inline=None,locate=()):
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
        if locate:
            x['locate']=[]; x['locations']=[]
            for needle,path in locate:
                assert p.stdout.count(needle)==files[path].count(needle)==1
                at=files[path].index(needle)
                x['locate'].append(p.stdout.index(needle))
                x['locations'].append(dict(file=path,line=files[path][:at].count(b'\n')+1,
                                           column=at-files[path].rfind(b'\n',0,at)))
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
# Retain the exact old refusal input as a positive.
row('block-comment-tail',{'unit.c':b'#include <x.h> /* still outside this slice */\n','inc/x.h':b''})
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

missing_limits='included file was not found'
limits_pos=('inc/limits.h',40,1)
alltypes=(root/'usr/include/bits/alltypes.h').read_bytes()
# Keep the old supplied-input set: the new group corridor reaches the
# missing second architecture header. The full corpus supplies it separately.
row('stdint',{'unit.c':b'#include <stdint.h>\n',pinned:features,
              'inc/stdint.h':(root/'usr/include/stdint.h').read_bytes(),
              'inc/bits/alltypes.h':alltypes},error='included file was not found',site=('inc/stdint.h',95,1))
row('limits',{'unit.c':b'#include <limits.h>\n',pinned:features,
               'inc/limits.h':(root/'usr/include/limits.h').read_bytes(),
               'inc/bits/alltypes.h':alltypes},error=missing_limits,site=limits_pos)

# Same-width blanks are an independent prior-route oracle, not a
# preprocessor fallback. Only the named, already-proven suffix is changed.
def tail_twin(name,files,path,comment,*,opts=(),value=None,error=None,former_error=None):
    assert files[path].count(comment)==1
    twin=case_dir(name+'-blank',{**files,path:files[path].replace(comment,b' '*len(comment))})
    reference=cozaic if former_error else (tail_old or cozaic)
    g=run([reference,*opts,'-E','-P','unit.c'],twin,status=bool(error))
    w=out/name
    if error:
        assert g.stderr==run([cozaic,*opts,'-E','-P','unit.c'],w,status=1).stderr
    else:
        assert g.stdout==(w/'unit.i').read_bytes()
        if value is not None:
            run([reference,*opts,'-c','unit.c','-MMD'],twin)
            assert all((w/k).read_bytes()==(twin/k).read_bytes() for k in ('unit.o','unit.d'))
    if tail_old:
        original=run([tail_old,*opts,'-E','-P','unit.c'],w,status=1)
        assert b'invalid quoted include path' in original.stderr or b'invalid angle include path' in original.stderr
        if former_error:
            # A later independent token admission moves the downstream
            # error, not the preceding include-tail boundary.
            assert run([tail_old,*opts,'-E','-P','unit.c'],twin,status=1).stderr == former_error

limits=(root/'usr/include/limits.h').read_bytes()
assert hashlib.sha256(limits).hexdigest()=='d6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12'
lim_comment=b'/* __LONG_MAX */'
assert lim_comment in limits.splitlines()[5]
limfiles={'unit.c':b'#include <limits.h>\n',pinned:features,'inc/limits.h':limits,
          'inc/bits/alltypes.h':alltypes}
former_wide_error=(b'inc/bits/alltypes.h:6:20: error: '
                  b'macro value must be a single integer or identifier token, or empty\n')
tail_twin('limits',limfiles,'inc/limits.h',lim_comment,opts=('-I','inc'),error=missing_limits,
          former_error=former_wide_error)
zparent=(root/'usr/include/zstd.h').read_bytes()
assert hashlib.sha256(zparent).hexdigest()=='9b4bc8245565c98ccfc61c07749928b57e7c0f6fddb0530c4f6aa1971893d88b'
zline=zparent.splitlines(keepends=True)[17]
zerrors=(root/'usr/include/zstd_errors.h').read_bytes()
assert hashlib.sha256(zerrors).hexdigest()=='66a8c3f71d12ea6e797e4f622f31f3f8f81c41b36f48cad4f5de7d8bfb6aac0a'
zroot=b'#define ZSTDERRORLIB_VISIBLE\n#define ZSTDERRORLIB_HIDDEN\n#include "inc/decl.h"\n'
scalar=b'int result(void){return tail_leaf();}\n'
leaf=b'#pragma once\nint tail_leaf(void){return 17;}\n'
notes=b'/* "retained" */\t/**/'
for label,eol in [('lf',b'\n'),('crlf',b'\r\n')]:
    def physical(files):
        return {k:v.replace(b'\n',eol) for k,v in files.items()}
    f=physical({'unit.c':zroot,'inc/decl.h':zline,'inc/zstd_errors.h':zerrors})
    w,x=row('tail-'+label+'-zstd',f,include=None)
    assert len(tokens((w/'unit.i').read_bytes()))==158
    tail_twin(x['name'],f,'inc/decl.h',b'/* list of errors */')
    if label=='crlf':
        f=physical(limfiles)
        _,x=row('tail-crlf-limits',f,error=missing_limits,site=limits_pos)
        tail_twin(x['name'],f,'inc/limits.h',lim_comment,opts=('-I','inc'),error=missing_limits,
                  former_error=former_wide_error)
    for form,dirarg,config,path in [('quote',b'"x.h"',None,'x.h'),('angle',b'<x.h>','inc','inc/x.h')]:
        n='tail-'+label+'-'+form
        prefix=b'#include '+dirarg
        opts=() if config is None else ('-I',config)
        original=physical({'unit.c':prefix+notes+b' // old line trivia\n'+scalar,path:leaf})
        value=17
        _,x=row(n,original,include=config,value=value,
                locate=((b'tail_leaf(void)',path),(b'result','unit.c')))
        tail_twin(x['name'],original,'unit.c',notes,opts=opts,value=value)
        eof=physical({'unit.c':prefix+b'/**/',path:leaf})
        _,x=row(n+'-eof',eof,include=config)
        tail_twin(x['name'],eof,'unit.c',b'/**/',opts=opts)
        err='invalid quoted include path' if config is None else 'invalid angle include path'
        for suffix,tail,reason in (
                ('junk',b'/* allowed */ extra\n',err),
                ('unclosed',b'/* open\n','unterminated block comment in source file'),
                ('exposed-quote',b'/* " */ "junk"\n',err)):
            data=physical({'unit.c':prefix+tail,path:leaf})
            row(n+'-'+suffix,data,include=config,error=reason)
            assert run([*ref,*opts,'-E','-P','unit.c'],out/(n+'-'+suffix),status=1).stderr
        multiline=physical({'unit.c':prefix+b'/* open\n close */\n'+scalar,path:leaf})
        row(n+'-multiline',multiline,include=config,value=17)
        miss=physical({'unit.c':prefix+b'/* valid */\n'})
        reason='open local source' if config is None else 'included file was not found'
        w,x=row(n+'-missing',miss,include=config,error=reason,
                worker_error={'file':'unit.c','line':1,'column':1,'reason':'missing supplied file: x.h'} if config is None else None)
        tail_twin(x['name'],miss,'unit.c',b'/* valid */',opts=opts,error=reason)
    # Whole-file lexical preflight still precedes provider I/O.
    unsafe=b'#include "missing.h"\n#include "x.h" /* A \0\n B */\n'
    row('tail-'+label+'-physical-byte',physical({'unit.c':unsafe}),error=
        'source must be non-NUL ASCII',site=('unit.c',2,21))
    for suffix,tail in [('masked-junk',b'/* A */ extra\n'),('masked-multiline',b'/* A\n B */\n')]:
        row('tail-'+label+'-'+suffix,physical({'unit.c':b'#if 0\n#include <missing.h> '+tail+
            b'#endif\nint result(void){return 0;}\n'}),value=0)

long=b'/*'+b'*xp'*129+b'*/'
root_tail=b'#include <x.h>'
row('tail-long',{'unit.c':root_tail+long+b'\n'+scalar,'inc/x.h':leaf},value=17)
for k in (0,61,128):
    aturn=3+3*k
    assert long[aturn:aturn+1]==b'x'
    row(f'tail-closer-{k}',{'unit.c':root_tail+long[:aturn]+b'/'+long[aturn+1:]+b'\n',
                         'inc/x.h':leaf},error='invalid angle include path')
for label,tail,header,v in [('initial',notes,leaf,17),('edited',notes,leaf.replace(b'17',b'19'),19),
                            ('bad',notes+b' junk',leaf,0),('restored',notes,leaf,17)]:
    args=dict(value=v) if v else dict(error='invalid quoted include path')
    row('tail-owned-'+label,{'unit.c':b'#include "x.h" '+tail+b'\n'+scalar,'inc/x.h':header},**args)
row('tail-no-config-angle',{'unit.c':root_tail+b'/**/\n','inc/x.h':leaf},include=None,
    error='only quoted project-local includes are supported',site=('unit.c',1,10))
row('tail-leading-comment',{'unit.c':b'#include /* gap\n*/ <x.h>\n'+scalar,'inc/x.h':leaf},value=17)
w=case_dir('tail-unpublished-reject',{'unit.c':(out/'tail-owned-initial/unit.c').read_bytes(),'inc/x.h':leaf})
run([cozaic,'-Iinc','-c','unit.c','-MMD'],w)
kept=[(w/k).read_bytes() for k in ('unit.o','unit.d')]
(w/'unit.c').write_bytes((out/'tail-owned-bad/unit.c').read_bytes())
assert b'invalid quoted include path' in run([cozaic,'-Iinc','-c','unit.c','-MMD'],w,status=1).stderr
assert [(w/k).read_bytes() for k in ('unit.o','unit.d')]==kept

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

def make_pair(tag,selected,mkdir_files,*,header=pinned,initial=features,changed=edited,dependencies=None):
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
            (dest/header).write_bytes(initial);os.utime(dest/header,(1700000000,)*2)
            cmd=[make,'-rR','--no-print-directory','app','LINKER='+local_cc,'COMPILER='+shlex.join(map(str,compiler))]
            run(cmd,dest);run(['./app'],dest);run([*cmd,'-q'],dest)
            expected=('selected.o: selected.c '+' '.join(dependencies or [header])+'\n').encode()
            def check_deps():
                dependency=(dest/'selected.d').read_bytes()
                if label=='cozaic':assert dependency==expected
                else:assert dependency.replace(bytes([92,10]),b' ').split()==expected.split()
            check_deps()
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
                (dest/header).write_bytes(changed);os.utime(dest/header,(1700000002,)*2)
                run([*cmd,'-q'],dest,status=1)
                rebuilt=run(cmd,dest).stdout
                assert b'-c selected.c' in rebuilt and b'-c other.c' not in rebuilt
                run(['./app','edit'],dest)
                check_deps()
            run([*cmd,'-q'],dest)
            assert (dest/'other.o').read_bytes()==held
            assert (dest/'other.o').stat().st_mtime_ns==1700000001*10**9

make_pair('edit',raw,{pinned:features,'features.h':shadow})
make_pair('tail',raw.replace(b'#include <features.h>\n',b'#include <features.h> /* selected profile */\n'),
          {pinned:features,'features.h':shadow})
make_pair('discovery',base+b'''#include "features.h"
#if _BSD_SOURCE
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
''',{pinned:features})
alltypes_path='inc/bits/alltypes.h'
signed_limit=b'#define __LONG_MAX 0x7fffffffffffffffL'
assert alltypes.count(signed_limit)==1
changed_limit=signed_limit.replace(b'7fffffffffffffff',b'8000000000000000')
assert len(signed_limit)==len(changed_limit)
make_pair('long',b'''#include <bits/alltypes.h>
#if ~__LONG_MAX < 0
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
''',{alltypes_path:alltypes},header=alltypes_path,initial=alltypes,
          changed=alltypes.replace(signed_limit,changed_limit))
arithmetic_path='inc/arithmetic.h'
arithmetic=br"#define VALUE (3+L'\0')"+b'\n'
make_pair('arithmetic',b'''#include <arithmetic.h>
#if VALUE == 3
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
''',{arithmetic_path:arithmetic},header=arithmetic_path,initial=arithmetic,
          changed=arithmetic.replace(br"L'\0'",br"L'\1'"))

# This is the whole, unchanged limits dependency tree on the initial
# build, not an extracted macro or a shape-control derivative.
bits_limits='inc/bits/limits.h'
limits_edit=limits.replace(b'0x7fffffffffffffffLL',b'0x7ffffffffffffffeLL')
assert len(limits_edit)==len(limits) and limits_edit!=limits
make_pair('limits',b'''#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#define _POSIX_SOURCE 1
#include <limits.h>
#if LLONG_MAX == LONG_MAX
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
''',{k:v for k,v in limfiles.items() if k!='unit.c'}|
    {bits_limits:(root/'usr/include/bits/limits.h').read_bytes()},
    header='inc/limits.h',initial=limits,changed=limits_edit,
    dependencies=['inc/limits.h',pinned,'inc/bits/alltypes.h',bits_limits])

if a.trace:
    trace=a.trace.resolve()
    for name,opened,miss,feeds,ok in (
        ('canonical-once',['unit.c','inc','only.h'],0,2,True),
        ('tail-lf-angle',['unit.c','inc','x.h'],0,2,True),('tail-lf-angle-junk',['unit.c'],0,1,False),
        ('tail-lf-quote',['unit.c','x.h'],0,2,True),('tail-lf-quote-junk',['unit.c'],0,1,False),
        ('tail-owned-initial',['unit.c','x.h','inc','x.h'],1,2,True),
        ('tail-lf-raw-splice',['unit.c'],0,1,False),
        ('missing-both',['unit.c','missing.h','inc','missing.h'],2,1,False),
        ('full-absent-cached',['only.h'],1,64,True),('full-present',['only.h'],0,64,False),
        ('full-no-possible-hit',[],0,64,False)):
        opts=[] if name.startswith('tail-lf-quote') else ['-Iinc']
        r=run([trace,*opts,'-E','-P','unit.c'],out/name,status=not ok)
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
