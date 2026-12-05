#!/usr/bin/env python3
"""Typed truth testing and short-circuit effects through native and Worker."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

here=Path(__file__).resolve().parent
sys.path.insert(0,str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

p=argparse.ArgumentParser(description=__doc__)
for name in ('compiler','baseline','unfused','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=name not in ('baseline','unfused'))
a=p.parse_args()
cozaic,root,out=map(Path.resolve,(a.compiler,a.reference_root,a.results))
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}

def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=25)
    assert r.returncode==expected,(argv,r.returncode,r.stdout,r.stderr)
    return r

gcc=root/'usr/bin/gcc'
make=root/'usr/bin/make'
target=run([gcc,'-dumpmachine']).stdout.decode().strip()
version=run([gcc,'-dumpfullversion']).stdout.decode().strip()
assert (target,version)==('x86_64-alpine-linux-musl','16.2.0')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-O2']
host=env.get('CC_LINKER','cc')
source='lp64_truth.c'
header='local/lp64_transport.h'
fixture=(here.parent/'fixtures/source'/source).read_bytes()
original=(here.parent/'fixtures/source'/header).read_bytes()
word=(here.parents[2]/'toolchain/word.h').read_bytes()
assert b'while (!z)' in word and b'if (c)' in word
fused_names={'lp_truth_while','lp_truth_not_for','lp_truth_branch'}

def body_bytes(path):
    raw,sections,symbols,_=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    return {f['name']:(code[f['value']:f['value']+f['size']],
                       sum(includes(f,at,size) for at,(size,_) in decoded.items()))
            for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}

def audit(path):
    raw,sections,symbols,relocations=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    test_counts={
        'lp_not_u':(1,0),'lp_not_s':(1,0),
        'lp_truth_and':(2,0),'lp_truth_or':(2,0),
        'lp_truth_mixed_and':(1,1),'lp_truth_mixed_or':(1,1),
        'lp_truth_while':(1,1),'lp_truth_for':(1,0),
        'lp_truth_not_for':(1,0),'lp_truth_branch':(1,0),
        'lp_truth_void':(2,0),'lp_truth_choice':(1,0),'lp_truth_stamp':(1,0),
    }
    assert funcs.keys()==test_counts.keys()
    for name,(wide,narrow) in test_counts.items():
        f=funcs[name]
        ins=[(at,size,op) for at,(size,op) in decoded.items() if includes(f,at,size)]
        assert sum(op=='test rax,rax' for _,_,op in ins)==wide,(name,ins)
        assert sum(op=='test eax,eax' for _,_,op in ins)==narrow,(name,ins)
        if name in fused_names:
            at=next(at for at,_,op in ins if op=='test rax,rax')
            assert code[at:at+5]==b'\x48\x85\xc0\x0f\x85',(name,ins)
        if name in ('lp_not_u','lp_not_s'):
            at=next(at for at,_,op in ins if op=='test rax,rax')
            assert code[at:at+9]==b'\x48\x85\xc0\x0f\x94\xc0\x0f\xb6\xc0',(name,ins)
        if name not in ('lp_truth_and','lp_truth_or','lp_truth_mixed_and','lp_truth_mixed_or'):continue
        calls=[(off-1,symbols[info>>32]['name']) for off,info,addend in relocations
               if includes(f,off-1,5) and addend==-4 and info&0xffffffff==4 and code[off-1]==0xe8]
        assert len(calls)==2,(name,calls)
        (left,lname),(right,rname)=calls
        assert lname.startswith('lp_truth_left') and rname.startswith('lp_truth_right')
        opcode='jne' if name.endswith('_or') else 'je'
        branch=[(at,int(op.split()[1],16)) for at,_,op in ins
                if left<at<right and op.startswith(opcode+' ')]
        assert len(branch)==1 and right+5<branch[0][1]<=f['value']+f['size'],(name,branch)
    return [sum(x[k] for x in test_counts.values()) for k in range(2)]

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-truth-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_bytes(fixture)
    shutil.copyfile(here/'lp64-truth-driver.c',w/'driver.c')
    (w/'Makefile').write_text('''app: lp64_truth.o driver.o
	$(LINKER) -o $@ $^
lp64_truth.o: lp64_truth.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_truth.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'64-bit integer operation outside scalar transport' in bad.stderr,bad.stderr
        (w/'dwords.c').write_text('''extern void done(int);
int narrow(int a,unsigned int b) {
    int r=0;
    if (a) r=!b;
    while (b) { b-=1; break; }
    for (;a;a-=1) { if (b) return a?1:2; break; }
    return ((a&&b)||(b&&!a))?3:r;
}
void narrow_void(int n){if(n)return;else done(n);}
''')
        run([base,'-c','dwords.c','-o','old.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'old.o').read_bytes()
    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_truth.o: lp64_truth.c local/lp64_transport.h\n'
    assert (w/'lp64_truth.d').read_bytes()==dep
    widths=audit(w/'lp64_truth.o')
    assert widths==[16,3],widths
    if a.unfused:
        run([a.unfused.resolve(),'-c',source,'-o','unfused.o'],w,settings=strict)
        run([host,'driver.o','unfused.o','-o','unfused'],w)
        run(['./unfused'],w)
        old=body_bytes(w/'unfused.o')
        new=body_bytes(w/'lp64_truth.o')
        assert old.keys()==new.keys()
        assert {f for f in new if new[f]!=old[f]}==fused_names
        for f in fused_names:
            assert len(old[f][0])-len(new[f][0])==8 and old[f][1]-new[f][1]==3,f
    for name in (source,'lp64_truth.o','driver.o'):shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT','lp64_truth.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    control={}
    for name,start,end,status in (
        ('high',b'lp_not_u(u64 x) { return !x; }',
         b'lp_not_u(u64 x) { unsigned int v=x; return !v; }',51),
        ('eager',b'return lp_truth_left(a) && lp_truth_right(b);',
         b'u64 x=lp_truth_left(a); i64 y=lp_truth_right(b); return x && y;',52),
        ('edge',b'if (!lp_truth_right(mode)) return 17;',
         b'if (lp_truth_right(mode)) return 17;',64),
    ):
        assert fixture.count(start)==1
        c=name+'.c'
        (w/c).write_bytes(fixture.replace(start,end))
        run([cozaic,'-c',c],w,settings=strict)
        if name=='edge':
            branch,_=body_bytes(w/'edge.o')['lp_truth_branch']
            assert b'\x48\x85\xc0\x0f\x84' in branch
        run([*ref,'-c',c,'-o','ref-'+name+'.o'],w)
        for obj in (name,'ref-'+name):
            run([host,'driver.o',obj+'.o','-o',obj],w)
            run(['./'+obj],w,expected=status)
        for ext in ('.c','.o'):shutil.copyfile(w/(name+ext),out/(name+ext))
        control[name]=status
    for name in ('app','lp64_truth.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {n for n in ('app','lp64_truth.o','driver.o')
            if (w/n).stat().st_mtime_ns!=1700000001*10**9}=={'app','lp64_truth.o'}
    assert (w/'lp64_truth.d').read_bytes()==dep
    assert (w/'lp64_truth.o').read_bytes()!=(out/'lp64_truth.o').read_bytes()
    shutil.copyfile(w/'lp64_truth.o',out/'edited.o')
    (out/'edited.h').write_bytes(edited)
    (out/'original.h').write_bytes(original)
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    # last-slash.py replays the original non-dword choice, now admitted.
    refused=[]
    for source_text,msg,gcc_status in (
        ('void v(void);int f(void){return !v();}', 'expected an integer value',1),
        ('void v(void);int f(void){return 0&&v();}', 'expected an integer value',1),
        ('struct P{int a,b;};int f(struct P x){if(x)return 1;return 0;}',
         'expected an integer value',1),
    ):
        (w/'boundary.c').write_text(source_text+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([source_text+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,shortCircuitCases=36,wideTests=widths[0],dwordTests=widths[1],
            validMutations=control,refused=refused,baselineDwordIdentical=bool(a.baseline),
            fusedBodies=sorted(fused_names),unfusedChecked=bool(a.unfused),
            object=hashlib.sha256((out/'lp64_truth.o').read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))
