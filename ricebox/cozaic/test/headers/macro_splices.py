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
fixture=Path(__file__).resolve().parent/'fixture'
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
        (b'#define F() foo\\\nbar\n',1,16,'retained whitespace'),
        (b'#define F() "inner \\\n text"\n',1,20,'outside quoted tokens and comments'),
        (b'#define F() "inner'+b'\\\\'+b'\r\n text"\r\n',1,20,'outside quoted tokens and comments'),
        (b'#define F() 0 /* comment \\\n comment */\n',1,26,'outside quoted tokens and comments'),
        (b'#define F() 0 // comment \\\n #define HIDDEN 2\n',1,26,'outside quoted tokens and comments'),
        (b'#define F() 0 // comment \\\n x\\\ny\n',1,26,'outside quoted tokens and comments'),
        (b'#define F(x) x \\\n',1,16,'requires a continued line'),
        (b'#define F \\\n (a)\n',1,11,'line splicing is supported only in #if or #elif expressions'),
    ]
    negatives=[]
    for text,line,col,reason in candidates:
        b=b'#include "missing.h"\r\n'+text
        (w/'bad.c').write_bytes(b)
        diag=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
        assert diag.stderr.startswith(f'bad.c:{line+1}:{col}: error: '.encode()) and reason.encode() in diag.stderr,(b,diag.stderr)
        assert not diag.stdout and kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
        negatives.append({'source':b.decode(),'line':line+1,'column':col,'reason':reason})
    # Parser-owned diagnostics still point into the original continuation.
    a=b'#define F(x, \\\r\n  7) x\r\n'
    (w/'bad.c').write_bytes(a)
    bad=run([cozaic,'-c','bad.c','-MMD'],w,expected=1,settings=strict)
    assert b'bad.c:2:3: error: expected function macro parameter name' in bad.stderr,bad.stderr
    assert kept==[(w/f).read_bytes() for f in ('bad.o','bad.d')]
    negatives.append({'source':a.decode(),'line':2,'column':3,'reason':'expected function macro parameter name'})
    (out/'macro-cut-negatives.json').write_text(json.dumps(negatives,indent=2)+'\n')
print('PASS GCC 16.2/Make 4.4.1: 45 original libevent header tokens, 5→6 isolated rebuild, exact inline ELF/PP, CRLF and failure coordinates')

def check_formals(prior):
    """Exact two-span binding, not arbitrary joined template spellings."""
    root_name='unit.c'
    proof=out/'formal-joins'
    cases=[]
    cut=b'\\\n'
    gap='function macro line splicing requires a continued line and retained whitespace'
    hidden='function macro line splicing must stay outside quoted tokens and comments'
    pp_flags=['-E','-P',root_name]
    host=env.get('CC_LINKER','cc')
    epoch=1700000000

    def files(name, inputs):
        target=proof/name
        for k, b in inputs.items():
            f=target/k
            f.parent.mkdir(parents=True,exist_ok=True)
            f.write_bytes(b)
        return target

    def position(file, data, at):
        return dict(file=file,line=data[:at].count(b'\n')+1,column=at-data.rfind(b'\n',0,at))

    def accepted(name, inputs, *, text=None, tokens=None, mapped=None, old=False, value=None):
        w=files(name,inputs)
        candidate=run([cozaic,*pp_flags],w,settings=strict)
        gcc_pp=run([*ref,*pp_flags],w)
        pp=candidate.stdout
        assert not candidate.stderr and not gcc_pp.stderr
        assert record_tokens(pp)==record_tokens(gcc_pp.stdout),(name,pp,gcc_pp.stdout)
        if text is not None:
            assert pp.strip()==gcc_pp.stdout.strip()==text,(name,pp,gcc_pp.stdout,text)
        if tokens is not None:
            assert record_tokens(pp)==tokens,(name,pp,tokens)
        if old:
            o=run([prior,*pp_flags],w,settings=strict)
            assert (o.stdout,o.stderr)==(pp,candidate.stderr)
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
        for label, replacement, marker in (
            ('body-reference',b'struct ty'+cut+b'pe *tqe_next;',physical_cut+b'pe *tqe_next;'),
            ('body-free',b'struct type *tqe_'+cut+b'next;',physical_cut+b'next;'),
        ):
            data=physical(raw.replace(body,replacement))
            rejected(tag+'-event-'+label,{root_name:inc,header:data},header,data.index(marker),gap,gcc_status=0)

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
        ):
            accepted(tag+'-'+label,{root_name:physical(source)},text=expected)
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
                 broken.index(physical_cut),gap)

        before=b'#include "missing.h"\n'
        for label, tail, which, reason, same in (
            ('wrong-delimiter',b'#define F(ty'+cut+b'pe +) 1\n',0,gap,True),
            ('number-formal',b'#define F(12'+cut+b'3) 1\n',0,gap,True),
            ('several-cuts',b'#define F(t'+cut+b'yp'+cut+b'e) type\n',0,gap,True),
            ('literal-prefix',b'#define F(u'+cut+b'8"a") 1\n',0,gap,True),
            ('earliest-argument',b'#define F(,ty'+cut+b'pe) type\n',0,gap,True),
            ('hidden-before',b'#define F(/* hi '+cut+b'there */ ty'+cut+b'pe) type\n',0,hidden,True),
            ('hidden-after',b'#define F(ty'+cut+b'pe) 1 // hidden '+cut+b'still\n',1,hidden,False),
            ('hidden-escaped',b'#define F(ty'+cut+b'pe) "escaped \\" and '+cut+b' still quoted"\n',1,hidden,False),
            ('bad-after',b'#define F(ty'+cut+b'pe) foo'+cut+b'bar\n',1,gap,False),
            ('invalid-next',b'#define F(ty'+cut+b'pe,ab'+cut+b'cd'+cut+b'ef) type\n',1,gap,False),
            ('comma-past-hard-gap',b'#define F(ty'+cut+b'pe'+cut+b', x) type\n',0,gap,True),
            ('terminal-cut',b'#define F(t'+cut,0,gap,True),
        ):
            source=physical(before+tail)
            at=list(splice.finditer(source))[which].start()
            rejected(tag+'-'+label,{root_name:source},root_name,at,reason,old=same)
        for label, source, marker, reason, gs in (
            ('duplicate-plain',b'#define F(ty'+cut+b'pe,type) type\n',b',type',
             'duplicate function macro parameter',1),
            ('duplicate-split',b'#define F(t'+cut+b'ype,typ'+cut+b'e) type\n',b',typ',
             'duplicate function macro parameter',1),
            ('reserved-va',b'#define F(__VA'+cut+b'_ARGS__) 1\n',b'__VA',
             '__VA_ARGS__ requires a variadic macro replacement',1),
            ('reserved-opt',b'#define F(__VA'+cut+b'_OPT__) 1\n',b'__VA',
             '__VA_OPT__ is unsupported in C11 mode',1),
            ('ninth',b'#define F(na'+cut+b'me,b,c,d,e,f,g,h,nine) 1\n',b',nine',
             'function macro admits at most eight named parameters',None),
            ('trailing-comma',b'#define F(na'+cut+b'me,) 1\n',b',)',
             'expected function macro parameter name',1),
            ('layout-conflict',b'#define F(a'+cut+b'bc) abc\n#define F(ab'+cut+b'c) abc\n',b'F(ab',
             'conflicting macro definition',0),
        ):
            data=physical(source)
            at=data.index(marker)+(marker[:1]==b',')
            rejected(tag+'-'+label,{root_name:data},root_name,at,reason,old=False,gcc_status=gs)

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

    with tempfile.TemporaryDirectory(prefix='cozaic-formal-make-') as temp:
        w=Path(temp)
        (w/'local').mkdir()
        (w/root_name).write_bytes(obj_root)
        (w/obj_header).write_bytes(definition)
        (w/'driver.c').write_text('int bound(void); int main(int argc,char **argv){(void)argv;return bound()!=(argc==1?3:7);}\n')
        (w/'Makefile').write_text('''app: unit.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COMPILER) -c $< -MMD
driver.o: driver.c
	$(LINKER) -c $< -o $@
-include unit.d
''')
        for name in (root_name,obj_header,'driver.c','Makefile'):
            os.utime(w/name,(epoch,epoch))
        cmd=[make,'-rR','--no-print-directory','app','COMPILER='+str(cozaic),'LINKER='+host]
        run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
        old_result=(w/'unit.o').read_bytes()
        outputs=('app','unit.o','driver.o')
        for name in outputs:os.utime(w/name,(epoch+1,epoch+1))
        (w/obj_header).write_bytes(changed);os.utime(w/obj_header,(epoch+2,epoch+2))
        run([*cmd,'-q'],w,expected=1)
        run(cmd,w);run(['./app','edit'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()!=old_result and (w/'unit.d').read_bytes()==b'unit.o: unit.c local/formal.h\n'
        assert {name for name in outputs if (w/name).stat().st_mtime_ns!=(epoch+1)*10**9}=={'unit.o','app'}
    (proof/'manifest.json').write_text(json.dumps(cases,indent=2)+'\n')
    print(f'PASS GCC16.2/Make4.4.1: {len(cases)} joined-formal cases, all eight slots, physical origins, exact PP/ELF/dependencies')

if args.formal_baseline:
    check_formals(args.formal_baseline.resolve())
