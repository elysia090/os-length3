#!/usr/bin/env python3
"""Pinned full-header and original source-coordinate checks for macro cuts."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

p=argparse.ArgumentParser(description=__doc__)
for name in ('compiler','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=True)
p.add_argument('--baseline',type=Path,help='also check the original refusal and equivalent inline object on the predecessor')
p.add_argument('--formal-baseline',type=Path,help='run the joined-formal gate against the preceding gap-only macro parser')
p.add_argument('--body-baseline',type=Path,help='run the joined fixed-reference gate against the preceding declaration-only parser')
args=p.parse_args()
cozaic,root,out=map(Path.resolve,(args.compiler,args.reference_root,args.results))
baseline=args.baseline.resolve() if args.baseline else None
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}
def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=20)
    assert r.returncode==expected,(argv,r.returncode,r.stdout,r.stderr)
    return r

gcc=root/'usr/bin/gcc'
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert version=='16.2.0',version
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/','-std=c11','-pedantic-errors']
make=root/'usr/bin/make'
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
fixture=Path(__file__).resolve().parent.parent/'fixtures/source'
splice=re.compile(rb'\\\r?\n')
def record_tokens(data):
    clean=re.sub(rb'/\*.*?\*/',b' ',data,flags=re.S)
    return re.findall(rb'[A-Za-z_]\w*|\S',clean)
header='local/keyvalq_struct.h'
raw=(root/'usr/include/event2/keyvalq_struct.h').read_bytes()
assert hashlib.sha256(raw).hexdigest()=='353f7341da0baf99451947a814ca97c76f409871bbe2db02fbccdbae0533348a'
assert len(splice.findall(raw))==8
out.mkdir(parents=True,exist_ok=True)
(out/'local').mkdir(exist_ok=True)
(out/header).write_bytes(raw)
entry='event2-preprocess.c'
(out/entry).write_text(f'#include "{header}"\n')
if baseline:
    prev=run([baseline,'-E','-P',entry],out,expected=1,settings=strict)
    assert b'local/keyvalq_struct.h:38:32:' in prev.stderr and not prev.stdout
pp=run([cozaic,'-E','-P',entry],out,settings=strict).stdout
assert record_tokens(pp)==record_tokens(run([*ref,'-E','-P',entry],out).stdout)
assert len(record_tokens(pp))==45
assert pp.count(b'tqe_next')==1
(out/'event2-preprocess.i').write_bytes(pp)

# Exact predecessor artifact match for equivalent source, plus pinned
# GCC behavior and a real numeric Make link/rebuild on raw continued input.
with tempfile.TemporaryDirectory(prefix='cozaic-macro-splice-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    source='macro_continued.c'
    local_header='local/macro_continued.h'
    shutil.copy(fixture/source,w/source)
    h=(fixture/local_header).read_bytes()
    (w/local_header).write_bytes(h)
    driver='''#include <string.h>
int macro_continued(int);
unsigned macro_continued_paste(void);
int main(int argc,char **argv) {
    return macro_continued(2)!=(argc==2 && !strcmp(argv[1],"edit")?6:5) ||
           macro_continued_paste()!=8u;
}
'''
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: macro_continued.o driver.o
	$(LINKER) -o $@ $^
macro_continued.o: macro_continued.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include macro_continued.d
''')
    for name in (source,local_header,'driver.c','Makefile'):
        os.utime(w/name,(1700000000,1700000000))
    host=env.get('CC_LINKER','cc')
    commands=[make,'-rR','--no-print-directory','app','COMPILER='+str(cozaic),'LINKER='+host]
    run(commands,w);run(['./app'],w);run([*commands,'-q'],w)
    obj=(w/'macro_continued.o').read_bytes()
    dep=b'macro_continued.o: macro_continued.c local/macro_continued.h\n'
    assert (w/'macro_continued.d').read_bytes()==dep
    run([*ref,'-c',source,'-o','reference.o','-MMD','-MF','reference.d','-MT','macro_continued.o'],w)
    assert (w/'reference.d').read_bytes()==dep
    run([host,'driver.c','reference.o','-o','reference'],w)
    run(['./reference'],w)
    expanded=run([cozaic,'-E','-P',source],w,settings=strict).stdout
    assert record_tokens(expanded)==record_tokens(run([*ref,'-E','-P',source],w).stdout)
    (w/local_header).write_bytes(splice.sub(b'',h))
    run([baseline or cozaic,'-c',source,'-o','inline.o'],w,settings=strict)
    assert (w/'inline.o').read_bytes()==obj
    assert run([baseline or cozaic,'-E','-P',source],w,settings=strict).stdout==expanded
    (w/local_header).write_bytes(h.replace(b'\n',b'\r\n'))
    run([cozaic,'-c',source,'-o','crlf.o'],w,settings=strict)
    assert (w/'crlf.o').read_bytes()==obj
    assert run([cozaic,'-E','-P',source],w,settings=strict).stdout==expanded
    outputs=('app','macro_continued.o','driver.o')
    for name in outputs:os.utime(w/name,(1700000001,1700000001))
    changed=h.replace(b'(b))',b'(b) + 1)')
    assert changed!=h
    (w/local_header).write_bytes(changed)
    os.utime(w/local_header,(1700000002,1700000002))
    run([*commands,'-q'],w,expected=1)
    run(commands,w);run(['./app','edit'],w);run([*commands,'-q'],w)
    assert {x for x in outputs if (w/x).stat().st_mtime_ns!=1700000001*10**9}=={'app','macro_continued.o'}
    assert (w/'macro_continued.o').read_bytes()!=obj and (w/'macro_continued.d').read_bytes()==dep
    run([*ref,'-c',source,'-o','reference.o'],w)
    run([host,'driver.c','reference.o','-o','reference'],w)
    run(['./reference','edit'],w)
    # Preserve the existing had-include-then-diagnose ordering: invalid
    # physical cuts must be detected before a missing include is read.
    safe=b'int ordinary(void){return 1;}\n'
    (w/'bad.c').write_bytes(safe)
    run([cozaic,'-c','bad.c','-MMD'],w,settings=strict)
    kept=[(w/f).read_bytes() for f in ('bad.o','bad.d')]
    # Each case is a complete root. Column counts are physical bytes.
    candidates=[
        (b'#define F() foo\0 \nbar\n',1,16,'source must be non-NUL ASCII'),
        (b'#define F() 0 /* comment \0\t\r\n comment */\r\n',1,26,'source must be non-NUL ASCII'),
        (b'#define F() 0 // comment \\\n x\0 \ny\n',2,3,'source must be non-NUL ASCII'),
        (b'#define F(x) x \\\n',1,16,'requires a continued line'),
    ]
    negatives=[]
    for text,line,col,reason in candidates:
        b=b'#include "missing.h"\r\n'+text
        (w/'bad.c').write_bytes(b)
        diag=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
        assert diag.stderr.startswith(f'bad.c:{line+1}:{col}: error: '.encode()) and reason.encode() in diag.stderr,(b,diag.stderr)
        assert not diag.stdout and kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
        negatives.append({'source':b.decode(),'line':line+1,'column':col,'reason':reason})
    for data in (
        b'#define F() foo\\\nbar\nF()\n',
        b'#define F() "inner \\\n text"\nF()\n',
        b'#define F() 0 /* comment \\\n comment */\nF()\n',
        b'#define F() 0 // comment \\\n #define HIDDEN 2\nF() HIDDEN\n',
        b'#define F() 0 // comment \\\n x\\\ny\nF()\n',
        b'#define F \\\n (1)\nF\n',
    ):
        (w/'bad.c').write_bytes(data)
        pp_flags=['-E','-P','bad.c']
        actual=run([cozaic,*pp_flags],w,settings=strict).stdout
        assert record_tokens(actual)==record_tokens(run([*ref,*pp_flags],w).stdout), data
        (w/'bad.c').write_bytes(splice.sub(b'',data))
        assert run([cozaic,*pp_flags],w,settings=strict).stdout==actual, data
    # Parser-owned diagnostics still point into the original continuation.
    a=b'#define F(x, \\\r\n  7) x\r\n'
    (w/'bad.c').write_bytes(a)
    bad=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
    assert b'bad.c:2:3: error: expected function macro parameter name' in bad.stderr,bad.stderr
    assert kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
    negatives.append({'source':a.decode(),'line':2,'column':3,'reason':'expected function macro parameter name'})
    (out/'macro-cut-negatives.json').write_text(json.dumps(negatives,indent=2)+'\n')
print('PASS GCC 16.2/Make 4.4.1: 45 original libevent header tokens, 5→6 isolated rebuild, exact inline ELF/PP, CRLF and failure coordinates')

def splice_cases(prior, proof):
    """Reuse the same owned artifact, GCC and diagnostic checks."""
    root_name='unit.c'
    cases=[]
    pp_flags=['-E','-P',root_name]
    host=env.get('CC_LINKER','cc')

    def files(name, inputs):
        target=proof/name
        for k, b in inputs.items():
            f=target/k
            f.parent.mkdir(parents=True,exist_ok=True)
            f.write_bytes(b)
        return target

    def position(file, data, at):
        return dict(file=file,line=data[:at].count(b'\n')+1,column=at-data.rfind(b'\n',0,at))

    def accepted(name, inputs, *, text=None, tokens=None, mapped=None, old=False,
                 inline=False, value=None, match_gcc=True):
        w=files(name,inputs)
        candidate=run([cozaic,*pp_flags],w,settings=strict)
        pp=candidate.stdout
        assert not candidate.stderr
        if match_gcc:
            gcc_pp=run([*ref,*pp_flags],w)
            assert not gcc_pp.stderr and record_tokens(pp)==record_tokens(gcc_pp.stdout),(name,pp,gcc_pp.stdout)
            if text is not None:assert gcc_pp.stdout.strip()==text,(name,gcc_pp.stdout,text)
        if text is not None:
            assert pp.strip()==text,(name,pp,text)
        if tokens is not None:
            assert record_tokens(pp)==tokens,(name,pp,tokens)
        if old:
            o=run([prior,*pp_flags],w,settings=strict)
            assert (o.stdout,o.stderr)==(pp,candidate.stderr)
        if inline:
            twin=files(name+'-inline',{file:splice.sub(b'',data) for file,data in inputs.items()})
            o=run([prior,*pp_flags],twin,settings=strict)
            assert (o.stdout,o.stderr)==(pp,candidate.stderr),name
        (w/'unit.i').write_bytes(pp)
        case=dict(name=name,inputs=list(inputs),pp='unit.i')
        if mapped:
            label,file,at=mapped
            case['locate']=[pp.index(label)]
            case['locations']=[position(file,inputs[file],at)]
        if value is not None:
            deps=b'unit.o: unit.c '+b' '.join(k.encode() for k in inputs if k!=root_name)+b'\n'
            run([cozaic,'-c',root_name,'-MMD'],w,settings=strict)
            run([*ref,'-c',root_name,'-o','gcc.o','-MMD','-MF','gcc.d','-MT','unit.o'],w)
            assert (w/'unit.d').read_bytes()==(w/'gcc.d').read_bytes()==deps
            (w/'driver.c').write_text(f'int bound(void); int main(void){{return bound()!={value};}}\n')
            for obj in ('unit.o','gcc.o'):
                run([host,'driver.c',obj,'-o','app'],w)
                run(['./app'],w)
            case['object']='unit.o'
        cases.append(case)
        return w

    def rejected(name, inputs, file, at, reason, *, old=True, gcc_status=None):
        w=files(name,inputs)
        diag={**position(file,inputs[file],at),'reason':reason}
        expected=f'{file}:{diag["line"]}:{diag["column"]}: error: {reason}\n'.encode()
        if gcc_status is not None:
            run([*ref,*pp_flags],w,expected=gcc_status)
        for cc in (cozaic,prior) if old else (cozaic,):
            for cmd in (pp_flags,['-c',root_name,'-o','old.o','-MMD']):
                (w/'old.o').write_bytes(b'old object')
                (w/'old.d').write_bytes(b'old dependency')
                r=run([cc,*cmd],w,expected=1,settings=strict)
                assert not r.stdout and r.stderr==expected,(name,r.stderr,expected)
                assert (w/'old.o').read_bytes()==b'old object' and (w/'old.d').read_bytes()==b'old dependency'
        cases.append(dict(name=name,inputs=list(inputs),error=diag))

    return cases,files,accepted,rejected

def check_make_edit(root_name,root_source,include,source,edit,before,after):
    epoch=1700000000
    host=env.get('CC_LINKER','cc')
    with tempfile.TemporaryDirectory(prefix='cozaic-splice-make-') as temp:
        w=Path(temp)
        (w/include).parent.mkdir(parents=True,exist_ok=True)
        (w/root_name).write_bytes(root_source)
        (w/include).write_bytes(source)
        (w/'driver.c').write_text(
            f'int bound(void); int main(int argc,char **argv){{(void)argv;return bound()!=(argc==1?{before}:{after});}}\n')
        (w/'Makefile').write_text('''app: unit.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include unit.d
''')
        for name in (root_name,include,'driver.c','Makefile'):
            os.utime(w/name,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+str(cozaic),'LINKER='+host]
        run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
        old_result=(w/'unit.o').read_bytes()
        outputs=('app','unit.o','driver.o')
        for name in outputs:os.utime(w/name,(epoch+1,epoch+1))
        (w/include).write_bytes(edit);os.utime(w/include,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,expected=1)
        run(cmd,w);run(['./app','edit'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()!=old_result
        assert (w/'unit.d').read_bytes()==f'unit.o: unit.c {include}\n'.encode()
        assert {name for name in outputs if (w/name).stat().st_mtime_ns!=(epoch+1)*10**9}=={'unit.o','app'}

def check_formals(prior):
    """Parameter binding across physical lines."""
    root_name='unit.c'
    proof=out/'formal-joins'
    cut=b'\\\n'
    gap='function macro line splicing requires a continued line and retained whitespace'
    pp_flags=['-E','-P',root_name]
    cases,files,accepted,rejected=splice_cases(prior,proof)
    inc=b'#include "local/keyvalq_struct.h"\n'
    shape=b'#define TAILQ_ENTRY(type)'
    head=b'#define TAILQ_HEAD(name, type)'
    assert raw.count(shape)==raw.count(head)==1
    joined_first=raw.replace(shape,b'#define TAILQ_ENTRY(ty'+cut+b'pe)')
    joined_later=raw.replace(head,b'#define TAILQ_HEAD(name, ty'+cut+b'pe)')
    joined_two=raw.replace(head,b'#define TAILQ_HEAD(na'+cut+b'me, ty'+cut+b'pe)')
    body=b'struct type *tqe_next;'
    assert raw.count(body)==1
    obj_header='local/formal.h'
    obj_root=b'#include "local/formal.h"\nint bound(void){return APPLY(3);}\n'
    definition=b'#define pick 7\n#define APPLY(pi'+cut+b'ck) (pick)\n'
    changed=definition.replace(cut+b'ck',cut+b'nx')
    assert len(changed)==len(definition) and changed!=definition

    for tag,eol in (('lf',b'\n'),('crlf',b'\r\n')):
        def physical(x):return x.replace(b'\n',eol)
        physical_cut=physical(cut)
        old=accepted(tag+'-event-original',{root_name:inc,header:physical(raw)},tokens=record_tokens(pp),old=True,
                     mapped=(b'tqe_next',header,physical(raw).index(b'TAILQ_ENTRY(evkeyval)')))
        for label, data in (('first',joined_first),('later',joined_later),('two',joined_two)):
            encoded=physical(data)
            w=accepted(tag+'-event-'+label,{root_name:inc,header:encoded},tokens=record_tokens(pp),
                       mapped=(b'tqe_next',header,encoded.index(b'TAILQ_ENTRY(evkeyval)')))
            assert w.joinpath('unit.i').read_bytes()==old.joinpath('unit.i').read_bytes()
            prior_r=run([prior,*pp_flags],w,expected=1,settings=strict)
            assert not prior_r.stdout and gap.encode() in prior_r.stderr
        data=physical(raw.replace(body,b'struct type *tqe_'+cut+b'next;'))
        accepted(tag+'-event-body-free',{root_name:inc,header:data},tokens=record_tokens(pp),inline=True)

        plain=[f'name{i}'.encode() for i in range(8)]
        value=b'10 11 12 13 14 15 16 17'
        for i in range(9):
            names=[b'na'+cut+n[2:] if j==i or i==8 else n for j,n in enumerate(plain)]
            uses=b' '.join(plain) if i==8 else plain[i]
            source=b'#define F('+b','.join(names)+b') '+uses+b'\nF(10,11,12,13,14,15,16,17)\n'
            accepted(tag+'-position-'+str(i),{root_name:physical(source)},text=value if i==8 else str(10+i).encode())

        for label, source, expected in (
            ('variadic',b'#define F(x, na'+cut+b'me, ...) name __VA_ARGS__\nF(1,2,3)\n',b'2 3'),
            ('digit',b'#define F(a'+cut+b'1) a1\nF(9)\n',b'9'),
            ('trivia',b'#define F(x,\t a'+cut+b'1 \t) a1\nF(0,9)\n',b'9'),
            ('comments',b'#define F( /* before */ a'+cut+b'1 /* after */ ) a1\nF(9)\n',b'9'),
            ('comma-after-retained-gap',b'#define F(ty'+cut+b'pe'+cut+b' ,x) type x\nF(3,9)\n',b'3 9'),
            ('quote',b'#define F(x, ta'+cut+b'g) #tag\n#define WORD 8\nF(0, WORD typed)\n',b'"WORD typed"'),
            ('paste',b'#define F(le'+cut+b'ft, right) left ## right\nF(ab,cd)\n',b'abcd'),
            ('bind-both',b'#define F(a'+cut+b'bc, ab'+cut+b'd) abd abc\nF(4,5)\n',b'5 4'),
            ('undef',b'#define F(a'+cut+b'bc) abc\nF(6)\n#undef F\n#define F(ab'+cut+b'd) abd\nF(7)\n',None),
            ('skipped',b'#if 0\n#define F(__VA'+cut+b'_ARGS__,__VA_ARGS__) no\n#endif\nstill\n',b'still'),
            ('exact-duplicate',b'#define F(a'+cut+b'bc) abc\n#define F(a'+cut+b'bc) abc\nF(6)\n',b'6'),
            ('equivalent-duplicate',b'#define F(a'+cut+b'bc) abc\n#define F(ab'+cut+b'c) abc\nF(6)\n',b'6'),
            ('several-cuts',b'#define F(t'+cut+b'yp'+cut+b'e) type\nF(4)\n',b'4'),
            ('comment-before',b'#define F(/* hi '+cut+b'there */ ty'+cut+b'pe) type\nF(4)\n',b'4'),
            ('comment-after',b'#define F(ty'+cut+b'pe) 1 // hidden '+cut+b'still\nF(4)\n',b'1'),
            ('continued-literal',b'#define F(ty'+cut+b'pe) "escaped \\" and '+cut+b' still quoted"\nF(4)\n',None),
            ('free-body-name',b'#define F(ty'+cut+b'pe) foo'+cut+b'bar\nF(4)\n',b'foobar'),
            ('second-formal',b'#define F(ty'+cut+b'pe,ab'+cut+b'cd'+cut+b'ef) type abcdef\nF(4,5)\n',b'4 5'),
            ('cut-before-comma',b'#define F(ty'+cut+b'pe'+cut+b', x) type x\nF(4,5)\n',b'4 5'),
        ):
            accepted(tag+'-'+label,{root_name:physical(source)},text=expected,inline=True)
        long_name=b'long_'+b't'*4096
        accepted(tag+'-long',{root_name:physical(b'#define F('+long_name[:17]+cut+long_name[17:]+
                 b') '+long_name+b'\nF(4)\n')},text=b'4')

        for label, model, value0 in (('object',definition,3),('edit',changed,7)):
            work=accepted(tag+'-'+label,{root_name:obj_root,obj_header:physical(model)},value=value0)
            twin=files(tag+'-'+label+'-uncut',{root_name:obj_root,obj_header:physical(splice.sub(b'',model))})
            t=run([prior,*pp_flags],twin,settings=strict)
            assert t.stdout==(work/'unit.i').read_bytes()
            run([prior,'-c',root_name,'-MMD'],twin,settings=strict)
            assert all((work/k).read_bytes()==(twin/k).read_bytes() for k in ('unit.o','unit.d'))
        broken=physical(definition.replace(cut+b'ck',cut+b'+k'))
        assert len(broken)==len(physical(definition))
        rejected(tag+'-same-size-reject',{root_name:obj_root,obj_header:broken},obj_header,
                 broken.index(b'+k'),'expected \',\' or \')\' after function macro parameter',old=False,gcc_status=1)

        parameter='expected function macro parameter name'
        for label, tail, marker, reason, gcc_status in (
            ('number-formal',b'#define F(12'+cut+b'3) 1\n',b'12',parameter,1),
            ('literal-prefix',b'#define F(u'+cut+b'8"a") 1\n',b'u',parameter,1),
            ('earliest-argument',b'#define F(,ty'+cut+b'pe) type\n',b',',parameter,1),
            ('terminal-cut',b'#include "missing.h"\n#define F(t'+cut,cut,
             'line splicing requires a continued line',None),
        ):
            source=physical(tail)
            rejected(tag+'-'+label,{root_name:source},root_name,source.index(physical(marker)),reason,
                     old=False,gcc_status=gcc_status)
        for label, source, marker, reason, gs in (
            ('duplicate-plain',b'#define F(ty'+cut+b'pe,type) type\n',b',type',
             'duplicate function macro parameter',1),
            ('duplicate-split',b'#define F(t'+cut+b'ype,typ'+cut+b'e) type\n',b',typ',
             'duplicate function macro parameter',1),
            ('reserved-va',b'#define F(__VA'+cut+b'_ARGS__) 1\n',b'__VA',
             '__VA_ARGS__ requires a variadic macro replacement',1),
            ('reserved-opt',b'#define F(__VA'+cut+b'_OPT__) 1\n',b'__VA',
             '__VA_OPT__ is unsupported in C11 mode',1),
            ('parameter-limit',b'#define F(na'+cut+b'me,'+
             b','.join(b'p%d'%i for i in range(126))+b',last) 1\n',b',last',
             'function macro admits at most 127 named parameters',None),
            ('trailing-comma',b'#define F(na'+cut+b'me,) 1\n',b',)',
             'expected function macro parameter name',1),
        ):
            data=physical(source)
            at=data.index(marker)+(marker[:1]==b',')
            rejected(tag+'-'+label,{root_name:data},root_name,at,reason,old=False,gcc_status=gs)

        redefinition = physical(b'#define F(a'+cut+b'bc) abc\n#define F(ab'+cut+b'c)  abc\nF(17)\n')
        accepted(tag+'-layout-redefinition',{root_name:redefinition},text=b'17')

    # Exact token budgets are identical after rebinding.
    fixed=b'#define F(a'+cut+b'rg) '
    accepted('body-cap',{root_name:fixed+b' '.join([b'arg']*160)+b'\n'},text=b'')
    source=fixed+b' '.join([b'arg']*161)+b'\n'
    rejected('body-cap-over',{root_name:source},root_name,source.index(b'('),
             'function macro template capacity exceeded',old=False)
    plans=b''.join(b'#define M%d(x) '%i+b' '.join([b'x']*160)+b'\n' for i in range(102))
    plans+=fixed+b' '.join([b'arg']*64)+b'\n'
    accepted('plan-cap',{root_name:plans},text=b'')
    extra=b'#define LAST(a'+cut+b'rg) arg\n'
    rejected('plan-cap-over',{root_name:plans+extra},root_name,len(plans)+extra.index(b'('),
             'function macro template capacity exceeded',old=False)

    check_make_edit(root_name,obj_root,obj_header,definition,changed,3,7)
    (proof/'manifest.json').write_text(json.dumps(cases,indent=2)+'\n')
    print(f'PASS GCC16.2/Make4.4.1: {len(cases)} joined-formal cases, all eight slots, physical origins, exact PP/ELF/dependencies')

def check_body_refs(prior):
    """Replacement-list token boundaries across physical lines."""
    entry='unit.c'
    proof=out/'body-joins'
    cases,files,accepted,rejected=splice_cases(prior,proof)
    cut=b'\\\n'
    gap='function macro line splicing requires a continued line and retained whitespace'
    body=b'struct type *tqe_next;'
    seam=b'ty'+cut+b'pe'
    inc=b'#include "local/keyvalq_struct.h"\n'
    assert raw.count(body)==1
    joined=raw.replace(body,b'struct '+seam+b' *tqe_next;')
    head=b'#define TAILQ_ENTRY(type)'
    both=raw.replace(head,b'#define TAILQ_ENTRY(t'+cut+b'ype)').replace(body,b'struct typ'+cut+b'e *tqe_next;')
    free=raw.replace(body,b'struct type *tqe_'+cut+b'next;')
    defs=b'#define type 73\n#define VALUE 41\n'
    obj_header='local/body.h'
    obj_root=b'#include "local/body.h"\nint bound(void){return APPLY(VALUE,7);}\n'
    start=defs+b'#define APPLY(type,tyqe) ('+seam+b')\n'
    edit=start.replace(cut+b'pe',cut+b'qe')
    broken=start.replace(cut+b'pe',cut+b'ze')
    assert len(start)==len(edit)==len(broken) and start!=edit!=broken
    pp_flags=['-E','-P',entry]

    for label,eol in (('lf',b'\n'),('crlf',b'\r\n')):
        def physical(x):return x.replace(b'\n',eol)
        original=physical(raw)
        twin=accepted(label+'-event-original',{entry:inc,header:original},old=True,
                      tokens=record_tokens(pp),
                      mapped=(b'tqe_next',header,original.index(b'TAILQ_ENTRY(evkeyval)')))
        for name,data in (('body-reference',joined),('body-and-formal',both)):
            raw_header=physical(data)
            w=accepted(label+'-event-'+name,{entry:inc,header:raw_header},tokens=record_tokens(pp),
                       mapped=(b'tqe_next',header,raw_header.index(b'TAILQ_ENTRY(evkeyval)')))
            assert (w/'unit.i').read_bytes()==(twin/'unit.i').read_bytes()
            previous=run([prior,*pp_flags],w,expected=1,settings=strict)
            assert not previous.stdout and gap.encode() in previous.stderr
        data=physical(free)
        accepted(label+'-event-free',{entry:inc,header:data},tokens=record_tokens(pp),inline=True)

        collision=defs+b'#define F(type) '+seam+b'\nF(VALUE)\n'
        accepted(label+'-collision',{entry:physical(collision)},text=b'41')
        accepted(label+'-collision-twin',{entry:physical(collision.replace(seam,b'type'))},text=b'41',old=True)
        for name,source,text in (
            ('hex-boundary',b'#define F(type) 0xA+'+seam+b'\nF(7)\n',None),
            ('utf8-separated',b'#define F(u8) u'+cut+b'8 "x"\nF(7)\n',None),
            ('quote',b'#define F(type) #'+seam+b'\n#define ARG 3\nF(ARG)\n',b'"ARG"'),
            ('digraph-quote',b'#define F(type) %:'+seam+b'\n#define ARG 3\nF(ARG)\n',b'"ARG"'),
            ('paste',b'#define F(lkey,rkey) lk'+cut+b'ey##rk'+cut+b'ey\nF(pr,ef)\n',b'pref'),
            ('digraph-paste',b'#define F(lkey,rkey) lk'+cut+b'ey %:%: rk'+cut+b'ey\nF(pr,ef)\n',b'pref'),
            ('empty-paste',b'#define F(lkey,rkey) lk'+cut+b'ey##rk'+cut+b'ey\nF(,tail)\n',b'tail'),
            ('chained-middle',b'#define F(a,middle,z) a##mid'+cut+b'dle##z\nF(,core,tail)\nF(head,core,)\n',None),
            ('digraph-chained-middle',b'#define F(a,middle,z) a%:%:mid'+cut+b'dle%:%:z\n'
             b'F(,core,tail)\nF(head,core,)\nF(head,one two three,tail)\n',None),
            ('retained-right-gap',b'#define F(type) '+seam+cut+b' + 1\nF(7)\n',None),
            ('fixed-with-variadic',b'#define F(type,...) '+seam+b' __VA_ARGS__\nF(7,8)\n',b'7 8'),
            ('masked-paste',b'#if 0\n#define F(type) '+seam+b' ##\n#endif\nok\n',b'ok'),
            ('masked-duplicate',b'#if 0\n#define F(type,type) '+seam+b'\n#endif\nok\n',b'ok'),
            ('same-raw-definition',b'#define F(type) '+seam+b'\n#define F(type) '+seam+b'\nF(7)\n',b'7'),
            ('equivalent-definition',b'#define F(type) '+seam+b'\n#define F(type) t'+cut+b'ype\nF(7)\n',b'7'),
            ('undef-rebind',b'#define F(type) '+seam+b'\nF(1)\n#undef F\n#define F(tyqe) ty'+cut+b'qe\nF(2)\n',None),
        ):
            accepted(label+'-'+name,{entry:physical(source)},text=text,inline=True)
        for name,model,result in (('object',start,41),('edit',edit,7)):
            w=accepted(label+'-'+name,{entry:obj_root,obj_header:physical(model)},value=result)
            old=files(label+'-'+name+'-inline',{entry:obj_root,obj_header:physical(splice.sub(b'',model))})
            assert run([prior,*pp_flags],old,settings=strict).stdout==(w/'unit.i').read_bytes()
            run([prior,'-c',entry,'-MMD'],old,settings=strict)
            assert all((w/f).read_bytes()==(old/f).read_bytes() for f in ('unit.o','unit.d'))
        inputs={entry:obj_root,obj_header:physical(broken)}
        accepted(label+'-same-size-unknown',inputs,inline=True)
        bad=files(label+'-same-size-reject',inputs)
        expected=[(w/f).read_bytes() for f in ('unit.o','unit.d')]
        for filename, value in zip(('unit.o','unit.d'),expected):
            (bad/filename).write_bytes(value)
        observed=run([cozaic,'-c',entry,'-MMD'],bad,expected=1,settings=strict)
        assert observed.stderr==b'unit.c:2:24: error: unknown variable\n', observed.stderr
        assert [(bad/f).read_bytes() for f in ('unit.o','unit.d')]==expected
        cases.append(dict(name=bad.name,inputs=list(inputs),phase='object',
                          error=dict(file=entry,line=2,column=24,reason='unknown variable')))

        for name,body_,ctx,call in (
            ('number-tail',b'0xE+'+seam,b'type',b'F(7)'),
            ('dot-number',b'.0e+'+seam,b'type',b'F(7)'),
            ('prefixed-literal',b'u'+cut+b'8"x"',b'u8',b'F(7)'),
            ('extend-name',seam+cut+b'X',b'type,typeX',b'F(7,9)'),
            ('second-hard-boundary',seam+cut+b'+1',b'type',b'F(7)'),
            ('free',b'OT'+cut+b'HER',b'type',b'F(7)'),
            ('variadic-special',b'__VA'+cut+b'_ARGS__',b'...',b'F(7)'),
        ):
            source=physical(b'#define OTHER type\n#define F('+ctx+b') '+body_+b'\n'+call+b'\n')
            accepted(label+'-'+name,{entry:source},inline=True)
        masked=physical(b'#if 0\n#define F(type) %:fr'+cut+b'ee\n#endif\nok\n')
        accepted(label+'-masked-invalid-template',{entry:masked},text=b'ok',inline=True)
        quoted=physical(b'#define F(type) "'+seam+b'" /* '+seam+b' */\nF(7)\n')
        accepted(label+'-quote-and-comment',{entry:quoted},text=b'"type"',inline=True)
        # A UCN is part of the same identifier through any physical cut.
        ucn=b'\\u03B1'
        ucn_tokens=re.compile(rb'(?:[A-Za-z0-9_]|\\u03B1)+|\+')
        for name,ctx,body_,text in (
            ('right-adjacent',b'type',seam+ucn,b'type'+ucn),
            ('left-adjacent',b'u03B1type',ucn+seam,ucn+b'type'),
            ('right-spaced',b'type',seam+b' '+ucn,b'7 '+ucn),
            ('left-spaced',b'type',ucn+b' '+seam,ucn+b' 7'),
            ('right-retained',b'type',seam+cut+b' + '+ucn,b'7 + '+ucn),
            ('left-retained',b'type',ucn+b' +'+cut+b' '+seam,ucn+b' + 7'),
            ('left-hard',b'u03B1type',b'\\'+cut+b'u03B1'+seam,ucn+b'type'),
            ('right-hard',b'type',seam+cut+ucn,b'type'+ucn),
        ):
            data=physical(b'#define F('+ctx+b') '+body_+b'\nF(7)\n')
            w=accepted(label+'-ucn-'+name,{entry:data},match_gcc=False)
            actual=(w/'unit.i').read_bytes()
            oracle=run([*ref,*pp_flags],w).stdout
            oracle=re.sub(rb'\\(?:u03b1|U000003b1)|\xce\xb1',lambda _:ucn,oracle,flags=re.I)
            assert ucn_tokens.findall(actual)==ucn_tokens.findall(oracle)==ucn_tokens.findall(text), (
                name,actual,oracle,text)
        for name,body_ in (('raw-left',b'\xce\xb1'+seam),('raw-right',seam+b'\xce\xb1')):
            data=physical(b'#define F(type) '+body_+b'\n')
            rejected(label+'-utf8-'+name,{entry:data},entry,data.index(b'\xce'),
                     'source must be non-NUL ASCII')
        for name,source,marker,reason,gs in (
            ('active-paste',b'#define F(type) '+seam+b' ##\nok\n',b'##',
             "macro '##' requires an operand on each side",1),
            ('split-paste-without-left-operand',b'#define F(type) #'+cut+b'# '+seam+b'\n',b'#'+cut,
             "macro '##' requires an operand on each side",1),
            ('split-stringify-missing-parameter',b'#define F(type) %:fr'+cut+b'ee\n',b'%:',
             "macro '#' must precede a parameter",1),
            ('active-duplicate',b'#define F(type,type) '+seam+b'\n',b',type',
             'duplicate function macro parameter',1),
        ):
            data=physical(source)
            at=data.index(physical(marker))+(marker[0:1]==b',')
            rejected(label+'-'+name,{entry:data},entry,at,reason,old=False,gcc_status=gs)

    capped=b'#define F(type) '+b' '.join([seam]*160)+b'\n'
    accepted('body-cap',{entry:capped},text=b'')
    cap_over=capped[:-1]+b' '+seam+b'\n'
    rejected('body-cap-over',{entry:cap_over},entry,cap_over.index(b'('),
             'function macro template capacity exceeded',old=False)
    check_make_edit(entry,obj_root,obj_header,start,edit,41,7)
    (proof/'manifest.json').write_text(json.dumps(cases,indent=2)+'\n')
    print(f'PASS GCC16.2/Make4.4.1: {len(cases)} joined body-reference cases, raw #/##, physical coordinates and exact scalar ELF')

if args.formal_baseline:
    check_formals(args.formal_baseline.resolve())
if args.body_baseline:
    check_body_refs(args.body_baseline.resolve())
