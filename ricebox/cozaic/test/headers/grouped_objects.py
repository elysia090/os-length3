#!/usr/bin/env python3
"""Closed literal source groups: full pinned CPP, exact legacy and invocation-bound effects."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

ap=argparse.ArgumentParser(description=__doc__)
for key in ('compiler','baseline','reference-root','tokenizer','results'):
    ap.add_argument('--'+key,type=Path,required=True)
a=ap.parse_args()
co,old,root,clang,out=map(Path.resolve,(a.compiler,a.baseline,a.reference_root,a.tokenizer,a.results))
env={**os.environ,'LC_ALL':'C'}
for k in ('CPATH','C_INCLUDE_PATH','CPLUS_INCLUDE_PATH','DEPENDENCIES_OUTPUT','GCC_EXEC_PREFIX',
          'COMPILER_PATH','GNUMAKEFLAGS','MAKEOVERRIDES','MAKEFLAGS','MAKEFILES','MFLAGS'):
    env.pop(k,None)
def run(argv,cwd=None,*,status=0,data=None):
    r=subprocess.run(argv,cwd=cwd,input=data,env=env,timeout=20,capture_output=True)
    assert r.returncode==status,(argv,cwd,r.returncode,r.stderr,r.stdout[:220])
    return r

gcc=root/'usr/bin/gcc'
assert run([gcc,'-dumpfullversion']).stdout==b'16.2.0\n'
target=run([gcc,'-dumpmachine']).stdout.strip().decode()
assert target=='x86_64-alpine-linux-musl'
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/16.2.0/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-nostdinc']
pp=['-E','-P']
group_reason='grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement'
overflow='signed integer overflow in preprocessing condition'
cases=[]

def files(stem,inputs):
    w=out/stem
    for name,content in inputs.items():
        f=w/name
        f.parent.mkdir(parents=True,exist_ok=True)
        f.write_bytes(content)
    return w

def tokens(data,cwd):
    p=run([clang,'-fsyntax-only','-x','cpp-output','-Xclang','-dump-tokens','-'],cwd,data=data)
    rows=p.stderr.splitlines()
    assert rows and all(b'\tLoc=<' in row for row in rows),(cwd,p.stderr)
    return [row.split(b'\t',1)[0] for row in rows if not row.startswith(b'eof ')]

def check(stem,unit,extra=None,*,error=None,legacy=False,oracle=0,phase='pp',
          include=None,deps=None,limit_lf=False,value=None):
    src={'unit.c':unit,**(extra or {})}
    w=files(stem,src)
    opts=[] if include is None else ['-I',include]
    args=[*opts,*pp,'unit.c']
    row=dict(name=stem,inputs=list(src))
    if include is not None:
        row['includeRoot']=include
    if deps is not None:
        row['deps']=deps
    if oracle is not None:
        g=run([*ref,*args],w,status=oracle)
        (w/'reference.i').write_bytes(g.stdout)
    if error:
        where,line,col,why=error
        expected=f'{where}:{line}:{col}: error: {why}\n'.encode()
        (w/'old.o').write_bytes(b'earlier object')
        (w/'old.d').write_bytes(b'earlier dependencies')
        obj=[*opts,'-c','unit.c','-o','old.o','-MMD']
        for flags in [obj]+([args] if phase=='pp' else []):
            r=run([co,*flags],w,status=1)
            assert not r.stdout and r.stderr==expected,(stem,r.stderr,expected)
            if legacy:
                before=run([old,*flags],w,status=1)
                assert (before.stdout,before.stderr)==(r.stdout,r.stderr)
        assert (w/'old.o').read_bytes()==b'earlier object'
        assert (w/'old.d').read_bytes()==b'earlier dependencies'
        row.update(phase=phase,error=dict(file=where,line=line,column=col,reason=why))
    else:
        r=run([co,*args],w)
        assert not r.stderr
        actual=r.stdout
        if legacy:
            assert (r.stdout,r.stderr)==(run([old,*args],w).stdout,b'')
        if oracle==0:
            assert not g.stderr and tokens(actual,w)==tokens(g.stdout,w),(stem,r.stdout,g.stdout)
        (w/'unit.i').write_bytes(actual[:-1] if limit_lf else actual)
        row['pp']='unit.i'
        if value is not None:
            row['object']='unit.o'
            (w/'driver.c').write_text(f'int result(void);int main(void){{return result()!={value};}}\n')
            want=('unit.o: '+' '.join(deps or src)+'\n').encode()
            for tool,obj in (([co],'unit.o'),(ref,'reference.o')):
                run([*tool,*opts,'-c','unit.c','-o',obj,'-MMD','-MF',obj+'.d','-MT','unit.o'],w)
                assert (w/(obj+'.d')).read_bytes()==want
                run(['cc','driver.c',obj,'-o','checker'],w);run(['./checker'],w)
        cases.append(row)
        return w,row,actual
    cases.append(row)
    return w,row,b''

def reject(stem,unit,line=1,col=11,why=group_reason,**kw):
    file=kw.pop('file','unit.c')
    return check(stem,unit,error=(file,line,col,why),**kw)

def pin(name):
    return (root/'usr/include'/name).read_bytes()

stdinc=b'#include <stdint.h>\n'
std={'inc/stdint.h':pin('stdint.h'),'inc/bits/alltypes.h':pin('bits/alltypes.h'),
     'inc/bits/stdint.h':pin('bits/stdint.h')}
assert hashlib.sha256(std['inc/stdint.h']).hexdigest()=='b6e77f1611e56cf499233172cab8bc09c0f7d937f3daa5ad552e1712fc6663e5'
assert hashlib.sha256(std['inc/bits/alltypes.h']).hexdigest()=='a8990c268ef62ec2e6963e757a0efad856ed4fd3611f6c28e7df17962697cc4c'
quotes=b'#define RAW(x) #x\n#define FWD(x) RAW(x)\n'
pastes=b'#define CAT(a,b) a ## b\n#define JOIN(a,b) CAT(a,b)\n'
probe=br'''#if WCHAR_MAX != 2147483647 || WCHAR_MIN != (-1-2147483647)
#error signed wchar profile is wrong
#endif
#if UINTPTR_MAX != UINT64_MAX || (1 ? -1 : UINT64_MAX) < 0
#error LP64 integer profile is wrong
#endif
'''+quotes+b'''RAW(WCHAR_MAX) FWD(WCHAR_MAX) FWD(WCHAR_MIN)
INT64_C(2) UINT64_C(2) INTMAX_C(2) UINTMAX_C(2)
'''
for label,unit,n in (('standard',stdinc,123),('standard-use',stdinc+probe,130)):
    w,row,text=check(label,unit,std,include='inc')
    assert len(tokens(text,w))==n
    before=run([old,'-I','inc',*pp,'unit.c'],w,status=1)
    assert not before.stdout
    assert before.stderr==f'inc/stdint.h:88:19: error: {group_reason}\n'.encode()
    if label=='standard-use':
        assert [x for x in text.splitlines() if x.strip()][-2].strip()==(
            br'''"WCHAR_MAX" "(0x7fffffff+L'\\0')" "(-1-0x7fffffff+L'\\0')"''')
        assert text.split()[-4:]==[b'2L',b'2UL',b'2L',b'2UL']
        at=text.index(br"""(0x7fffffff+L'\\0')""")
        site=unit.index(b'FWD(WCHAR_MAX)')
        row['locate']=[at]
        row['locations']=[dict(file='unit.c',line=unit[:site].count(b'\n')+1,
                               column=site-unit.rfind(b'\n',0,site))]

reject('limits-not-admitted',b'#include <limits.h>\n',28,18,file='inc/limits.h',legacy=True,include='inc',
       extra={'inc/limits.h':pin('limits.h'),'inc/bits/limits.h':pin('bits/limits.h'),
              'inc/bits/alltypes.h':pin('bits/alltypes.h'),'inc/features.h':pin('features.h')})

body=br"""#define L 77
#define G (0xE + L'\0' + 1)
#define A MID
#define MID G
#define FINAL(x) G
#if 2*A != 30 || !defined(A)
#error closed group precedence/presence
#endif
A RAW(A) FWD(A) CAT(pre_,A) JOIN(,A) JOIN(A,) FINAL(7)
"""
for label,eol in [('lf',b'\n'),('crlf',b'\r\n')]:
    same=quotes+pastes+body
    w,row,text=check('sinks-'+label,same.replace(b'\n',eol))
    expect=br"(0xE + L'\0' + 1)"
    start=text.index(expect)
    row.update(locate=[start,start+len(expect)-1],
               locations=[dict(file='unit.c',line=13,column=1)]*2)
    assert br'''"A" "(0xE + L'\\0' + 1)" pre_A''' in text
    invalid=pastes+br"#define G (1+L'\0')"+b'\nJOIN(pre_,G)\n'
    reject('bad-paste-'+label,invalid.replace(b'\n',eol),4,1,
           'macro token paste must form exactly one preprocessing token',oracle=1)
    # A separate raw token 'L' expands; the original prefixed quote does not.
    prefix=b'#define I(x) x\n'+quotes+br"""L'\0' L
I(L'\0') I(L)
FWD(L'\0') FWD(L)
"""
    for tag,definition in [('direct',b'#define L (1+2)\n'),('alias',b'#define L A\n#define A (1+2)\n')]:
        check('source-literal-prefix-'+tag+'-'+label,(definition+prefix).replace(b'\n',eol))
    prefix=b'#define L (1+2)\n'+prefix
    old_prefix=prefix.replace(b'(1+2)',b'(1)')
    check('legacy-literal-prefix-'+label,old_prefix.replace(b'\n',eol),oracle=None,legacy=True)

first=br"#define G (0xA + L'\0')"
w,row,text=check('same-gap',first+b'\n'+first.replace(b' + ',b' \t +   ')+b'\n'+quotes+b'G FWD(G)\n')
assert text.splitlines()[-1]==br'''(0xA + L'\0') "(0xA + L'\\0')"'''
reject('different-gap',first+b'\n'+first.replace(b'A +',b'A+')+b'\n',2,9,
       'conflicting macro definition',oracle=1)
legacy_group=b'#define G (-1 - 2)'
check('legacy-gap',legacy_group+b'\n'+legacy_group.replace(b' - ',b'   - \t ')+b'\n'+quotes+b'G FWD(G)\n',
      legacy=True)
new_group=legacy_group.replace(b'2)',br"2 + L'\0')")
for name,left,right in [('legacy-first',legacy_group,new_group),('source-first',new_group,legacy_group)]:
    reject(name,left+b'\n'+right+b'\nG\n',2,9,'conflicting macro definition',oracle=1)

for name,g in [('plus',b'(1+2)'),('negative-plus',b'(-1+2)'),('three-terms',b'(-1-2-3)'),
               ('unary-not-needed',b'(1-2+3)'),('protected-slash',br"(1+L'/'-1)")]:
    check(name,b'#define G '+g+b' // tail payload not emitted\nG\n')

for name,g in [('multiply',b'(1*2)'),('four-terms',b'(-1-2-3-4)'),('macro-name',b'(OTHER+1)'),
               ('macro-after-sign',b'(1+OTHER)'),('split-char-prefix',br"(1+L '\0')"),
               ('empty',b'()'),('long-suffix',b'(1+2L)'),('post-increment',b'(1++2)'),
               ('exponent-join',b'(0xE+1)'),('nested',b'(1+(2))'),('comma',b'(1+2,3)'),
               ('string',b'(1+"0")'),('internal-block-comment',b'(1 /* scope */ +2)'),
               ('tail-block-comment',b'(1+2) /* scope */'),('unclosed-literal',br"(1+L'\0)"),
               ('unsupported-char-prefix',br"(1+u'\0')")]:
    reject(name,b'#define G '+g+b'\n',legacy=True,oracle=int(name=='unclosed-literal'))
check('exponent-separated',b'#define G (0xE +1)\n#if G==15\nG\n#endif\n')
splice=b'#define G (1+'+bytes([92,10])+br"L'\0')"+b'\n'
reject('unsupported-physical-cut',splice,1,14,'line splicing is supported only in #if or #elif expressions',
       legacy=True)
for tool in (old,co):
    cmd=run([tool,*pp,'-DG=(1+2)','-x','c','-'],status=1,data=b'G\n')
    assert cmd.stderr==b'-:1:1: error: invalid command-line integer macro\n'
check('inactive-malformed',b'#if 0\n#define G (1+bad\n#endif\nsteady\n',legacy=True)
check('not-eager',br"#define G (0x7fffffffffffffff + L'\1')"+b'\n#ifdef G\navailable\n#endif\nG\n')
high=br"#define G (0x7fffffffffffffff + L'\1')"+b'\n'
check('short-circuit',high+b'#if 0 && G\nwrong\n#endif\nG\n')
reject('eval-overflow',high+b'#if G\nwrong\n#endif\n',2,5,overflow,oracle=1)
reject('syntax-in-dead-operand',br"#define G (0+L'\q')"+b'\n#if 0 && G\nwrong\n#endif\n',
       2,10,'unsupported conditional character escape',oracle=1)
check('type-only',br"#define G (0xffffffffu+L'\0')"+b'\n#if (1 ? -1 : G) < 0\nwrong\n#else\nright\n#endif\n')
for opens in (63,64):
    code=br"#define G (1+L'\0')"+b'\n#if '+b'('*opens+b'G'+b')'*opens+b'\nright\n#endif\n'
    if opens==63:check('depth64',code)
    else:reject('depth65',code,2,69,'conditional expression nesting exceeds 64')
    check('legacy-depth-'+str(opens),code.replace(br"(1+L'\0')",b'(1)'),legacy=True)
reject('child-first',b'#include <value.h>\n#if 0 && G\n1\n#endif\n#if  G + 08\n1\n#endif\n',
       5,6,overflow,include='inc',extra={'inc/value.h':high},oracle=1)
reject('caller-after-child',b'#define G (0+1)\n#if G + 08\n1\n#endif\n',2,9,
       'invalid conditional integer token',oracle=1)

frame=br"(7+L'\0')"
for n in (128,129):
    ext=b'('+b' '*(n-len(frame))+frame[1:]
    hdr=b'#define G '+ext
    layout=b'#include "h.h"\nG\n'
    if n==128:
        _,_,raw=check('raw-span-128',layout,{'h.h':hdr})
        assert ext in raw
    else:
        reject('raw-span-129',layout,file='h.h',extra={'h.h':hdr})
spaced=b'#define G ('+b' '*180+b'-1 - 2)\n'
check('legacy-long-spaces',spaced+spaced.replace(b' '*180,b' '*200)+quotes+b'G FWD(G)\n',legacy=True)
pre=b''.join(f'#define P{i} {i}\n'.encode() for i in range(255))+first+b'\n'
check('equal-at-live-cap',pre+b'#include "h.h"\n#undef P0\n#define A G\nA\n',
      {'h.h':first.replace(b' + ',b'  +   ')+b'\n'})
reject('new-at-live-cap',pre+b'#define FULL (1+2)\n',257,9,'too many object-like macros')
dense_group=br"(0x7fffffff + L'\0' + 7)"
dense=128*1024-2-len(dense_group)
start=b'#include "h.h"\n'+b' '*dense
w,row,raw=check('dense-output-fit',start+b'G',{'h.h':b'#define G '+dense_group+b'\n'},limit_lf=True)
assert raw==b'\n\n'+b' '*dense+dense_group+b'\n'
reject('dense-output-over',start+b' G',2,dense+2,'expanded source exceeds 128 KiB',
       extra={'h.h':b'#define G '+dense_group+b'\n'})

ordinary=b'int result(void){return G;}\n'
w,row,text=check('ordinary-scalar-unmodified',b'#define G (1+2)\n'+ordinary,value=3)
w_old=files('scalar-direct',{'unit.c':ordinary.replace(b'G',b'(1+2)')})
run([old,'-c','unit.c','-MMD'],w_old)
assert (w/'unit.o').read_bytes()==(w_old/'unit.o').read_bytes()
w_direct=files('wide-direct',{'unit.c':ordinary.replace(b'G',frame)})
why=run([old,'-c','unit.c'],w_direct,status=1).stderr.decode().strip().split(': error: ',1)[1]
reject('wide-no-type-change',b'#define G '+frame+b'\n'+ordinary,2,25,why,phase='object')

choose=b'''#include "value.h"
#if !defined(G)
int result(void){return 23;}
#elif G == 3
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
'''
pos=br"#define G (3+L'\0')"; pth='inc/value.h'
valid=pos+b'\n'
edit=valid.replace(br"L'\0'",br"L'\1'")
gone=b' '*len(pos)+b'\n'
bad=valid.replace(b')',b']')
assert len({len(valid),len(edit),len(gone),len(bad)})==1
for tag,hdr,value in [('first',valid,11),('edit',edit,19),('removed',gone,23),('restored',valid,11)]:
    check('owned-'+tag,choose,{pth:hdr},include='inc',value=value)
reject('owned-bad',choose,file=pth,extra={pth:bad},include='inc',oracle=1)
shadow={pth:valid,'value.h':edit}
check('resident-quote-shadow',choose,shadow,include='inc',deps=['unit.c','value.h'],value=19)
check('resident-angle-select',choose.replace(b'"value.h"',b'<value.h>'),shadow,include='inc',
      deps=['unit.c',pth],value=11)

(out/'manifest.json').write_text(json.dumps(cases,indent=2)+'\n')
print(f'PASS {len(cases)} closed-group native cases and unchanged pinned stdint.h (123/130 tokens)')
