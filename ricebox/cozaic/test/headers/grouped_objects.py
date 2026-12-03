#!/usr/bin/env python3
"""Borrowed source replacements: whole pinned CPP and exact legacy/late-bound behavior."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

ap=argparse.ArgumentParser(description=__doc__)
for key in ('compiler','baseline','reference-root','tokenizer','results'):
    ap.add_argument('--'+key,type=Path,required=True)
ap.add_argument('--limits-baseline',type=Path,help='also test the complete late-binding limits package')
ap.add_argument('--format-baseline',type=Path,help='also test the whole quoted-tail format header')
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
          include=None,deps=None,limit_lf=False,value=None,ref_options=()):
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
        g=run([*ref,*ref_options,*args],w,status=oracle)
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
                dependency=(w/(obj+'.d')).read_bytes()
                if obj=='unit.o':assert dependency==want
                else:assert dependency.replace(bytes([92,10]),b' ').split()==want.split()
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

check('limits-shared-forms',b'#include <limits.h>\n',
      {'inc/limits.h':pin('limits.h'),'inc/bits/limits.h':pin('bits/limits.h'),
       'inc/bits/alltypes.h':pin('bits/alltypes.h'),'inc/features.h':pin('features.h')},
      include='inc',deps=['unit.c','inc/limits.h','inc/features.h','inc/bits/alltypes.h','inc/bits/limits.h'])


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

for name,g in [('multiply',b'(1*2)'),('four-terms',b'(-1-2-3-4)'),('lone-unary-name',b'(-OTHER)'),
               ('defined-operator',b'(1+defined)'),('split-char-prefix',br"(1+L '\0')"),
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

def late_limits(previous):
    reason='grouped macro name must resolve to one integer token or an ordinary unbound identifier'
    def ok(name,unit,extra=None,**kw):
        return check('named-'+name,unit,extra,**kw)
    def bad(name,unit,line,col,why=reason,**kw):
        return reject('named-'+name,unit,line,col,why,**kw)

    limits=pin('limits.h')
    assert hashlib.sha256(limits).hexdigest()=='d6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12'
    path='inc/limits.h'
    deps=['unit.c',path,'inc/features.h','inc/bits/alltypes.h','inc/bits/limits.h']
    system={x:pin(x[4:]) for x in deps[1:]}
    pre=b'''#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
'''
    base=pre+b'#include <limits.h>\n'
    posix=pre+b'#define _POSIX_SOURCE 1\n#include <limits.h>\n'
    widths=b'''#if LONG_MAX != 0x7fffffffffffffffL || LLONG_MAX != 0x7fffffffffffffffLL
#error bad max
#endif
#if LONG_MIN != (-0x7fffffffffffffffL-1) || LLONG_MIN != (-0x7fffffffffffffffLL-1)
#error bad min
#endif
#if ULONG_MAX != 0xffffffffffffffffUL || ULLONG_MAX != 0xffffffffffffffffULL
#error bad unsigned max
#endif
#if ~(LONG_MAX) >= 0 || ~(LLONG_MAX) >= 0 || -1 < ULONG_MAX || -1 < ULLONG_MAX
#error bad signedness
#endif
'''
    form=quotes+b'''RAW(LONG_MIN) FWD(LONG_MIN) FWD(ULONG_MAX)
RAW(LLONG_MIN) FWD(LLONG_MIN) FWD(ULLONG_MAX)
'''
    expected=b'''"LONG_MIN" "(-0x7fffffffffffffffL-1)" "(2UL*0x7fffffffffffffffL+1)"
"LLONG_MIN" "(-0x7fffffffffffffffLL-1)" "(2ULL*0x7fffffffffffffffLL+1)"'''
    posix_gate=b'#if LONG_BIT != 64 || PAGESIZE != 4096 || SSIZE_MAX != LONG_MAX\n#error POSIX\n#endif\n'
    direct=files('named-direct-object-control',{'unit.c':b'int result(void){return 17;}\n'})
    run([previous,'-c','unit.c'],direct)
    for label,preamble,order in (('base',base,deps[:-1]),('posix',posix+posix_gate,deps)):
        w,_,text=ok(label+'-spellings',preamble+widths+form,system,include='inc',deps=order)
        assert len(tokens(text,w))==6
        assert b'\n'.join(line.strip() for line in text.splitlines() if line.lstrip().startswith(b'"'))==expected
        assert run([previous,'-I','inc',*pp,'unit.c'],w,status=1).stderr==(
               f'{path}:28:18: error: {group_reason}\n'.encode())
        w,_,text=ok(label+'-linked',preamble+widths+b'int result(void){return 17;}\n',
                    system,include='inc',deps=order,value=17)
        assert len(tokens(text,w))==10
        assert (w/'unit.o').read_bytes()==(direct/'unit.o').read_bytes()

    bindings=b'#define MIN_L (-MAX_L-1)\n#define A MIN_L\n'
    rebound=bindings+quotes+pastes+b'''#if A != -1
#error unbound name must be zero only here
#endif
#define MAX_L 7
#if A != -8
#error first value
#endif
MIN_L RAW(MIN_L) FWD(MIN_L) JOIN(,MIN_L)
#undef MAX_L
#define CURRENT 9
#define VALUE CURRENT
#define MAX_L VALUE
#if A != -10
#error rebound value
#endif
MIN_L RAW(MIN_L) FWD(MIN_L) JOIN(MIN_L,)
#undef MAX_L
#define MAX_L UNBOUND
MIN_L RAW(MIN_L) FWD(MIN_L)
#undef MAX_L
MIN_L RAW(MIN_L) FWD(MIN_L)
#define MAX_L 0xE
#if A != -15
#error token boundary/value
#endif
MIN_L FWD(MIN_L) JOIN(,MIN_L)
'''
    for label,eol in [('lf',b'\n'),('crlf',b'\r\n')]:
        unit=rebound.replace(b'\n',eol)
        _,item,text=ok('rebound-'+label,unit)
        assert b'"(-7-1)"' in text and b'"(-9-1)"' in text
        assert b'"(-UNBOUND-1)"' in text and b'"(-MAX_L-1)"' in text
        assert b'(-0xE -1) "(-0xE-1)"' in text
        at=unit.rindex(b'MIN_L FWD(MIN_L)')
        atout=text.rindex(b'(-0xE -1) "')
        loc=dict(file='unit.c',line=unit[:at].count(b'\n')+1,column=1)
        item.update(locate=[atout,atout+len(b'(-0xE -1)')-1],locations=[loc,loc])
    ok('three-independent-operands',b'#define A 7\n#define B 9\n#define C 3\n#define G (A+B*C)\n'
       b'#if G != 34\n#error precedence\n#endif\nG\n')
    # The same tokens use uintmax_t in #if and the existing unsigned
    # int wrap in ordinary C. No C grammar or conversions were changed.
    w,_,_=ok('preprocessing-versus-c-width',b'''#define TOP 0xffffffffu
#define WIDTH_VALUE (TOP + 1u)
#if WIDTH_VALUE != 0x100000000ULL
#error preprocessing width
#endif
int result(void){return WIDTH_VALUE!=0;}
''',value=0)
    plain=files('named-direct-u32-control',{'unit.c':b'int result(void){return (0xffffffffu+1u)!=0;}\n'})
    run([previous,'-c','unit.c'],plain)
    assert (w/'unit.o').read_bytes()==(plain/'unit.o').read_bytes()
    bad('integer-syntax-check-only',bindings+b'#define MAX_L 09\n#if 0 && A\n#endif\n',4,10,
        'invalid conditional integer token',oracle=1)
    bad('caller-after-leaf',bindings+b'#define MAX_L 1\n#if A + 08\n#endif\n',4,9,
        'invalid conditional integer token',oracle=1)
    maximum=b'#define MAX_L 0x7fffffffffffffffL\n#define G (MAX_L+1)\n'
    ok('overflow-demand-suppressed',maximum+b'#if 0 && G\nwrong\n#endif\nG\n')
    bad('overflow-demanded',maximum+b'#if G\nwrong\n#endif\n',3,5,overflow,oracle=1)

    cycle=b'#define A V\n#define V (A+1)\n'
    for name in (b'A',b'V'):
        recursive='recursive grouped macro expansion is unsupported'
        bad('active-'+name.decode(),cycle+name+b'\n',3,1,recursive)
        bad('active-check-only-'+name.decode(),cycle+b'#if 0 && '+name+b'\n#endif\n',3,10,recursive)
    ok('dormant-active',cycle+quotes+pastes+b'#if defined(V)\npresent\n#endif\nRAW(V) CAT(pre_,V)\n')
    dormant=b'#define N "abc"\n#define G (1+N)\n'
    ok('dormant-quoted',dormant+quotes+pastes+b'#ifdef G\npresent\n#endif\nRAW(G) CAT(pre_,G)\n')
    bad('future-quoted',dormant+b'G\n',3,1)
    past=quotes+b'#define G (1+N)\n#define N 7\nG\n#undef N\n#define Q "abc"\n#define N Q\n'
    bad('rebound-to-quote-through-alias',past+b'FWD(G)\n',9,5)
    for tag,definition in [
        ('empty',b'#define N\n'),('operator',b'#define N ~\n'),
        ('function',b'#define N(x) x\n'),('quoted-character',b"#define N 'a'\n"),
        ('alias-cycle',b'#define N C\n#define C N\n'),('reserved-unbound',b'#define N __MISSING\n')]:
        prefix=definition+b'#define G (1+N)\n'
        bad('terminal-'+tag,prefix+b'G\n',prefix.count(b'\n')+1,1)
    bad('forward-invalid-paste',pastes+b'#define N 7\n#define G (1+N)\nJOIN(pre_,G)\n',5,1,
        'macro token paste must form exactly one preprocessing token',oracle=1)

    live=b'#define R 1\n#define G (R +2)\n'
    full=b''.join(f'#define U{i} {i}\n'.encode() for i in range(254))+live
    ok('live-cap-equal-rebind',full+b'#include "equal.h"\n#undef U0\n#undef R\n#define R 7\nG\n',
       {'equal.h':b'#define G (R   +2)\n'})
    for n in (128,129):
        frame=b'('+b' '*(n-len(b'(N+1)'))+b'N+1)'
        src=b'#include "cap.h"\nG\n'
        hdr=b'#define N 7\n#define G '+frame
        if n==128:ok('source-cap-fit',src,{'cap.h':hdr})
        else:bad('source-cap-over',src,2,11,group_reason,file='cap.h',extra={'cap.h':hdr})
    front=b'#define N 0xE\n#define G (0x7fffffffffffffffL+N-1)\n'
    expected=b'(0x7fffffffffffffffL+0xE -1)'
    capacity=128*1024
    pad=capacity-3-len(expected)
    start=b'#include "extent.h"\n'+b' '*pad
    _,_,output=ok('dense-fit',start+b'G',{'extent.h':front},limit_lf=True)
    assert output==b'\n\n\n'+b' '*pad+expected+b'\n'
    bad('dense-over',start+b' G',2,pad+2,'expanded source exceeds 128 KiB',extra={'extent.h':front})

    # Same named byte extent and first offset across Worker requests,
    # then dormant, invalid, and restoration on the actual full header.
    ll=b'#define LLONG_MAX  0x7fffffffffffffffLL'
    edited=limits.replace(ll,ll.replace(b'fffLL',b'ffeLL'))
    removed=limits.replace(ll,b' '*len(ll))
    invalid=limits.replace(ll,ll[:-1]+b'X')
    assert len({len(limits),len(edited),len(removed),len(invalid)})==1
    choose=posix+b'''#if !defined(LLONG_MAX)
int result(void){return 23;}
#elif LLONG_MAX == LONG_MAX
int result(void){return 11;}
#else
int result(void){return 19;}
#endif
'''
    for label,hdr,val in [('owned-first',limits,11),('owned-edit',edited,19),('owned-removed',removed,23),
                          ('owned-restored',limits,11)]:
        ok(label,choose,{**system,path:hdr},include='inc',deps=deps,value=val)
    bad('owned-reject',choose,32,20,'macro value must be a single integer or identifier token, or empty',
        file=path,include='inc',extra={**system,path:invalid},oracle=1)

def format_macros(previous):
    definition='macro value must be a single integer or identifier token, or empty'
    leaf='quoted-tail macro prefix must resolve to one string token or an ordinary unbound identifier'
    def ok(name,unit,extra=None,**kw):
        return check('format-'+name,unit,extra,ref_options=('-undef',),**kw)
    def bad(name,unit,line,col,why=leaf,**kw):
        return reject('format-'+name,unit,line,col,why,ref_options=('-undef',),**kw)
    path='inc/inttypes.h'
    header=pin('inttypes.h')
    assert hashlib.sha256(header).hexdigest()=='01a5b59471e351039310fc1cfb8bf8cf89e53ef957236118876ea20aea743bfb'
    deps=['unit.c',path,'inc/features.h','inc/stdint.h','inc/bits/alltypes.h','inc/bits/stdint.h']
    profiles={x:pin(x[4:]) for x in deps[1:]}
    # GCC already supplies these. Both values are used only by the
    # tested existing conditions; Cozaic does not synthesize predefines.
    seeds=b'''#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
'''
    root_unit=seeds+b'#include <inttypes.h>\n'
    formats=re.findall(rb'^#define (\w+)\s+(__PRI64|__PRIPTR)\s+("[^"\\]*")$',header,re.M)
    assert len(formats)==55 and sum(x[1]==b'__PRI64' for x in formats)==44
    use=root_unit+b''.join(name+b'\n' for name,_,_ in formats)
    pre=dict(include='inc',deps=deps)
    for tag,unit,count in [('stock',root_unit,216),('stock-all',use,326)]:
        w,item,text=ok(tag,unit,profiles,**pre)
        assert len(tokens(text,w))==count
        old=run([previous,'-Iinc',*pp,'unit.c'],w,status=1)
        assert not old.stdout and old.stderr==f'{path}:36:16: error: {definition}\n'.encode()
        if tag=='stock-all':
            emitted=[line for line in text.splitlines() if line.startswith(b'"')]
            assert emitted==[b'"l"'+suffix for _,_,suffix in formats]
            start=text.index(b'"l""d"')
            site=unit.index(b'PRId64')
            location=dict(file='unit.c',line=unit[:site].count(b'\n')+1,column=1)
            item.update(locate=[start,start+3,start+5],locations=[location]*3)

    # At full capacity, an equal replacement is checked before allocation.
    redef=b'#define PRId64 __PRI64 \t "d"\n'
    n=root_unit.count(b'\n')
    ok('full-redefine',root_unit+redef+b'PRId64\n',profiles,**pre)
    bad('full-gap-conflict',root_unit+redef.replace(b'64 \t "',b'64"'),n+1,9,
        'conflicting macro definition',extra=profiles,oracle=1,**pre)
    bad('full-plus-one',b'#define EXTRA 1\n'+root_unit,222,9,'too many object-like macros',
        extra=profiles,file=path,oracle=0,**pre)

    wrappers=b''.join(b'#undef '+k+b'\n' for k in
                      (b'PRId8',b'PRId16',b'PRId32',b'PRIi8',b'PRIi16'))
    actual=root_unit+wrappers+quotes+pastes+b'''PRId64 RAW(PRId64) FWD(PRId64) CAT(pre_,PRId64)
CAT(,PRId64) CAT(PRId64,) JOIN(L,PRId64)
#undef __PRI64
#define __PRI64 ""
PRId64 FWD(PRId64)
#undef __PRI64
#define PREFIX "zz"
#define __PRI64 PREFIX
PRId64 FWD(PRId64)
'''
    _,_,text=ok('authentic-sinks',actual,profiles,**pre)
    assert br'''"PRId64" "\"l\" \"d\"" pre_PRId64''' in text
    assert b'L"l""d"' in text and br'''"\"\" \"d\""''' in text
    assert br'''"zz""d" "\"zz\" \"d\""''' in text
    for tag,arg in [('before',b'JOIN(1,PRId64)'),('after',b'JOIN(PRId64,"z")')]:
        unit=root_unit+wrappers+pastes+arg+b'\n'
        bad('authentic-paste-'+tag,unit,unit.count(b'\n'),1,
            'macro token paste must form exactly one preprocessing token',extra=profiles,oracle=1,**pre)

    # Same extent and the same defining offsets in successive Worker requests.
    first=b'#define __PRI64  "l"'
    edit=header.replace(first,first.replace(b'"l"',b'"q"'))
    gone=header.replace(first,b' '*len(first))
    assert first in header and len({len(header),len(edit),len(gone)})==1 and edit!=header
    _,_,text=ok('stock-edited',use,{**profiles,path:edit},**pre)
    emitted=[line for line in text.splitlines() if line.startswith(b'"')]
    assert emitted==[(b'"q"' if k==b'__PRI64' else b'"l"')+s for _,k,s in formats]
    ok('stock-removed',root_unit,{**profiles,path:gone},**pre)
    bad('stock-live-removed',use,n+1,1,extra={**profiles,path:gone},oracle=0,**pre)

    body=b'''#define ALIAS L
#define PAIR ALIAS"d"
PAIR FWD(PAIR)
#undef ALIAS
#define ALIAS "l"
PAIR FWD(PAIR)
#undef ALIAS
PAIR FWD(PAIR)
'''
    imm=b'#include "pair.h"\nPAIR\n'
    for mode,eol in [('lf',b'\n'),('crlf',b'\r\n')]:
        _,_,text=ok('late-gap-'+mode,(quotes+body).replace(b'\n',eol))
        assert br'''L "d" "L\"d\""''' in text
        assert br'''"l""d" "\"l\"\"d\""''' in text
        assert br'''ALIAS"d" "ALIAS\"d\""''' in text
        h=b'#define PREFIX "l"\n#define PAIR PREFIX "d" /* kept tail */ // end'
        ok('same-line-eof-'+mode,imm.replace(b'\n',eol),{'pair.h':h.replace(b'\n',eol)})
        bad('included-failure-'+mode,imm.replace(b'\n',eol),3,1,
            extra={'pair.h':b'#define P 1\n#define PAIR P "d"\nPAIR\n'.replace(b'\n',eol)},
            file='pair.h',oracle=0)

    withheld=b'#define PAIR X "d"\n'
    for tag,prefix in [
        ('reserved',b'#define X __UNKNOWN\n'),('numeric',b'#define X 1\n'),
        ('character',b"#define X 'a'\n"),('empty',b'#define X\n'),
        ('operator',b'#define X ~\n'),('function',b'#define X(a) a\n'),
        ('compound',b'#define X (1)\n'),('other-list',b'#define X Y "q"\n'),
        ('alias-cycle',b'#define X Y\n#define Y X\n'),('active-list',b'#define X PAIR\n')]:
        unit=withheld+prefix
        ok('dormant-'+tag,unit+quotes+pastes+b'#if defined(PAIR)\nRAW(PAIR) CAT(pre_,PAIR)\n#endif\n')
        bad('live-'+tag,unit+b'PAIR\n',unit.count(b'\n')+1,1)
    quoted=withheld+b'#define X "l"\n#define ALIAS PAIR\n'
    for token in (b'PAIR',b'ALIAS'):
        bad('condition-'+token.decode(),quoted+b'#if 0 && '+token+b'\n#endif\n',4,10,
            'string literals are not allowed in preprocessing conditions',oracle=1)
    ok('masked-use',quoted+b'#if 0\n#if PAIR\nwrong\n#endif\n#define N M "x" "outside"\n#endif\n')

    for prefix in (b'L',b'u',b'U',b'u8'):
        tag=prefix.decode()
        w,_,_=bad('old-refusal-prefix-'+tag,b'#define PAIR '+prefix+b'"d"\n',1,14,definition,oracle=0)
        assert run([previous,*pp,'unit.c'],w,status=1).stderr==f'unit.c:1:14: error: {definition}\n'.encode()
        ok('explicit-gap-prefix-'+tag,b'#define PAIR '+prefix+b' "d"\nPAIR\n')
    ok('original-literal-prefix',b'#define X "l"\n#define L X "d"\n'+quotes+
       b'L"unused" L FWD(L"unused") FWD(L)\n')
    for tag,spell in [('character',b"X 'd'"),
                      ('escaped',br'X "a\"b"'),('three',b'X "d" "e"'),
                      ('comment-middle',b'X /* old unsupported gap */ "d"'),
                      ('junk',b'X "d" /* tail */ x'),('block-across',b'X "d" /*\nclosed */'),
                      ('too-wide',b'X "12345678901234"'),('overlong-name',b'A'*64+b' "d"')]:
        w,_,_=bad('old-refusal-'+tag,b'#define PAIR '+spell+b'\n',1,14,definition,oracle=0)
        assert run([previous,*pp,'unit.c'],w,status=1).stderr==f'unit.c:1:14: error: {definition}\n'.encode()
    ok('short-byte-bounds',b'#define PAIR '+b'A'*63+b' "1234567890123"\nPAIR\n')
    for extent in (128,129):
        span=b'X'+b' '*(extent-4)+b'"d"'
        unit=b'#define PAIR '+span+b'\nPAIR\n'
        if extent==128:ok('raw-span-128',unit)
        else:bad('raw-span-129',unit,1,14,definition,oracle=0)
    left,right=b'"abcdefghijklm"',b'"nopqrstuvwxyz"'
    p64=b'#define X '+left+b'\n#define PAIR X '+right+b'\n'
    cap=128*1024
    pad=cap-3-len(left+right)
    start=b'#include "extent.h"\n'+b' '*pad
    _,_,text=ok('dense-fit',start+b'PAIR',{'extent.h':p64},limit_lf=True)
    assert text==b'\n\n\n'+b' '*pad+left+right+b'\n'
    bad('dense-over',start+b' PAIR',2,pad+2,'expanded source exceeds 128 KiB',
        extra={'extent.h':p64})

    http=pin('openssl/http.h')
    extract=b'\n'.join(http.splitlines()[24:28])+b'\n'
    assert extract.startswith(b'#define OSSL_HTTP_NAME "http"\n') and b'OSSL_HTTPS_NAME "://"' in extract
    ok('other-real-format-spelling',b'#include "other.h"\nOSSL_HTTP_PREFIX OSSL_HTTPS_PREFIX\n',
       {'other.h':extract})

closed_cases=len(cases)
if a.limits_baseline:
    late_limits(a.limits_baseline.resolve())
limit_cases=len(cases)-closed_cases
if a.format_baseline:
    format_macros(a.format_baseline.resolve())
(out/'manifest.json').write_text(json.dumps(cases,indent=2)+'\n')
print(f'PASS {closed_cases} closed-group native cases and unchanged pinned stdint.h (123/130 tokens)')
if a.limits_baseline:
    print(f'PASS {limit_cases} late-leaf cases and complete pristine limits.h base/POSIX CPP/ELF')
if a.format_baseline:
    print(f'PASS {len(cases)-closed_cases-limit_cases} quoted-tail cases; pristine inttypes.h (216/326 tokens, 256 live slots)')
