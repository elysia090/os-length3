#!/usr/bin/env python3
"""Explicit long suffix, compact payload, and pinned ordinary codegen."""
import argparse
import hashlib
import itertools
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
for name in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+name,type=Path,required=name!='baseline')
p.add_argument('--hex-baseline',type=Path,help='also replay the exact pre-full-width hex compiler')
p.add_argument('--tokenizer',type=Path,help='Clang PP token comparison for the whole-header hex gate')
a=p.parse_args()
cozaic,root,out=map(Path.resolve,(a.compiler,a.reference_root,a.results))
env={**os.environ,'LC_ALL':'C'}
for key in ('MAKEFLAGS','MFLAGS','MAKEOVERRIDES','GNUMAKEFLAGS','MAKEFILES','CPATH','C_INCLUDE_PATH'):
    env.pop(key,None)
strict={**env,'PATH':''}

def run(argv,cwd=None,expected=0,settings=env):
    r=subprocess.run(list(map(str,argv)),cwd=cwd,env=settings,capture_output=True,timeout=30)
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
stem='lp64_literal_suffix'
source=stem+'.c'
header='local/lp64_transport.h'
original=(here.parent/'fixtures/source'/header).read_bytes()
ricebox=here.parents[2]
align='n = (n + 7) & ~7ul;'
allocation='512 + (4ul << d->p2) * d->max'
assert align in (ricebox/'you/src/rg/ignore.h').read_text()
assert allocation in (ricebox/'you/src/re/dfa.h').read_text()
dfa=allocation.replace('d->p2','p2').replace('d->max','max')
suffixes=['l','L']+[u+l if order else l+u for l,u,order in itertools.product('lL','uU',(0,1))]
forms=list(itertools.product(('4294967295','037777777777','0xffffffff'),suffixes))

alignment=f'u64 lp_lit_align(u64 n){{{align}return n;}}'
rank='int lp_lit_rank(int x){return x+1L<0u;}'
fixture=f'#include "{header}"\n'+f'''
{alignment}
{rank}
u64 lp_lit_dfa(unsigned int p2,unsigned int max){{return {dfa};}}
int lp_lit_unsigned_rank(int x){{return x+1UL<0u;}}
u64 lp_lit_shift(void){{return 1L<<32;}}
u64 lp_lit_shift_unsigned(void){{return 1uL<<63;}}
u64 lp_lit_count(u64 x){{return x>>1L;}}
unsigned int lp_lit_narrow(void){{return 0xffffffffL;}}
u64 lp_lit_zero(void){{return 0L;}}
u64 lp_lit_stamp(u64 x){{return (x+LP_STAMP)&~7UL;}}
'''
driver=f'#include "{header}"\n'
driver+='''
_Static_assert(sizeof(int)==4 && sizeof(long)==8,"pinned target LP64");
u64 lp_lit_align(u64),lp_lit_dfa(unsigned int,unsigned int),lp_lit_count(u64);
u64 lp_lit_shift(void),lp_lit_shift_unsigned(void),lp_lit_zero(void),lp_lit_stamp(u64);
unsigned int lp_lit_narrow(void);
int lp_lit_rank(int),lp_lit_unsigned_rank(int);
'''
for index,(digits,suffix) in enumerate(forms):
    unsigned='u' in suffix.lower()
    nominal='unsigned long' if unsigned else 'long'
    lit=digits+suffix
    fixture+=f'u64 lp_lit_v_{index}(void){{return {lit};}}\n'
    fixture+=f'u64 lp_lit_t_{index}(void){{return ~{lit}+(~{lit}<0);}}\n'
    driver+=f'u64 lp_lit_v_{index}(void),lp_lit_t_{index}(void);\n'
    driver+=f'_Static_assert(_Generic({lit},{nominal}:1,default:0),"literal type");\n'
driver+='''
int main(int argc,char **argv){
    (void)argv;
    if(lp_lit_align(0x100000001UL)!=0x100000008UL)return 122;
    if(lp_lit_rank(-2)!=1||lp_lit_unsigned_rank(-2)!=0)return 123;
    if(lp_lit_shift()!=(1UL<<32)||lp_lit_shift_unsigned()!=(1UL<<63)||
       lp_lit_count(1UL<<63)!=(1UL<<62))return 124;
    if(lp_lit_narrow()!=0xffffffffu||lp_lit_zero()!=0)return 125;
    if(lp_lit_stamp((1UL<<36)+2)!=(1UL<<36)+(argc==2?16UL:8UL))return 126;
'''
for index,(_,suffix) in enumerate(forms):
    bit=0 if 'u' in suffix.lower() else 1
    driver+=f'if(lp_lit_v_{index}()!=0xffffffffUL||lp_lit_t_{index}()!=0xffffffff0000000{bit}UL)return 127;\n'
align_inputs=(0,1,7,8,9,2**31,2**32+3,2**63+2,2**64-1)
for n in align_inputs:
    driver+=f'if(lp_lit_align({n}UL)!={((n+7)&~7)%2**64}UL)return 128;\n'
dfas=list(itertools.product((0,1,4,8,31,32,63),(0,1,1234,2**32-1)))
for power,max_ in dfas:
    driver+=f'if(lp_lit_dfa({power}u,{max_}u)!={(512+(4<<power)*max_)%2**64}UL)return 129;\n'
driver+='return 0;}\n'

def audit(path):
    raw,sections,symbols,relocs=read_et_rel(path)
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(path,code)
    funcs={f['name']:f for f in symbols if f['bind']==1 and f['type']==2 and f['section']==text['index']}
    def lines(name):
        return [(at,word) for at,(size,word) in decoded.items() if includes(funcs[name],at,size)]
    def exact(name,mnemonic,hexbytes):
        tail=bytes.fromhex(hexbytes)
        matches=[at for at,word in lines(name) if word==mnemonic]
        assert len(matches)==1 and code[matches[0]:matches[0]+len(tail)]==tail,(name,lines(name))
    for index,(_,suffix) in enumerate(forms):
        exact(f'lp_lit_v_{index}','mov eax,0xffffffff','b8 ff ff ff ff')
        signed='u' not in suffix.lower()
        assert len([word for _,word in lines(f'lp_lit_t_{index}') if word=='not rax'])==2
        cond='setl' if signed else 'setb'
        assert any(word==cond+' al' for _,word in lines(f'lp_lit_t_{index}'))
    exact('lp_lit_narrow','mov eax,0xffffffff','b8 ff ff ff ff')
    assert not any(word=='mov eax,eax' for _,word in lines('lp_lit_narrow'))
    exact('lp_lit_align','not rax','48 f7 d0')
    exact('lp_lit_dfa','shl rax,cl','48 d3 e0')
    exact('lp_lit_shift','shl rax,0x20','48 c1 e0 20')
    exact('lp_lit_shift_unsigned','shl rax,0x3f','48 c1 e0 3f')
    exact('lp_lit_count','shr rax,1','48 d1 e8')
    assert not relocs

out.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='cozaic-lp64-literal-suffix-') as tmp:
    w=Path(tmp)
    (w/'local').mkdir()
    (w/header).write_bytes(original)
    (w/source).write_text(fixture)
    (w/'driver.c').write_text(driver)
    (w/'Makefile').write_text('''app: lp64_literal_suffix.o driver.o
	$(LINKER) -o $@ $^
lp64_literal_suffix.o: lp64_literal_suffix.c
	$(COZAIC) -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include lp64_literal_suffix.d
''')
    for name in (source,header,'driver.c','Makefile'):os.utime(w/name,(1700000000,1700000000))
    cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
         'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
    if a.baseline:
        base=a.baseline.resolve()
        bad=run([base,'-c',source],w,expected=1,settings=strict)
        assert b'integer literal outside 32-bit subset' in bad.stderr,bad.stderr
        dwords='unsigned int same(void){return 0xffffffffu;}\nint eq(int x){return x<0100;}\n'
        (w/'dwords.c').write_text(dwords)
        run([base,'-c','dwords.c','-o','baseline.o'],w,settings=strict)
        run([cozaic,'-c','dwords.c'],w,settings=strict)
        assert (w/'dwords.o').read_bytes()==(w/'baseline.o').read_bytes()
        (w/'dwords.c').write_text(dwords.replace('0xffffffffu','0xffffffffL'))
        run([cozaic,'-c','dwords.c','-o','projected.o'],w,settings=strict)
        assert (w/'projected.o').read_bytes()==(w/'baseline.o').read_bytes()

    run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
    dep=b'lp64_literal_suffix.o: lp64_literal_suffix.c local/lp64_transport.h\n'
    assert (w/(stem+'.d')).read_bytes()==dep
    audit(w/(stem+'.o'))
    for name in (source,'driver.o',stem+'.o'):
        shutil.copyfile(w/name,out/name)
    run([*ref,'-c',source,'-o','ref.o','-MMD','-MF','ref.d','-MT',stem+'.o'],w)
    assert (w/'ref.d').read_bytes()==dep
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref'],w)
    controls={}
    for name,from_,to,expected in (
        ('width',alignment,alignment.replace('7ul','7u'),122),
        ('rank',rank,rank.replace('1L','1UL'),123),
    ):
        assert fixture.count(from_)==1
        c=name+'.c'
        (w/c).write_text(fixture.replace(from_,to))
        run([cozaic,'-c',c],w,settings=strict)
        run([*ref,'-c',c,'-o','ref-'+name+'.o'],w)
        for refname in (name,'ref-'+name):
            run([host,'driver.o',refname+'.o','-o',refname],w)
            run(['./'+refname],w,expected=expected)
        for ext in ('.c','.o'):shutil.copyfile(w/(name+ext),out/(name+ext))
        controls[name]=expected
    for name in ('app',stem+'.o','driver.o'):os.utime(w/name,(1700000001,1700000001))
    edited=original.replace(b'LP_STAMP 13u',b'LP_STAMP 14u')
    assert edited!=original
    (w/header).write_bytes(edited);os.utime(w/header,(1700000002,1700000002))
    run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
    assert {name for name in ('app',stem+'.o','driver.o')
            if (w/name).stat().st_mtime_ns!=1700000001*10**9}=={'app',stem+'.o'}
    assert (w/(stem+'.d')).read_bytes()==dep
    assert (w/(stem+'.o')).read_bytes()!=(out/(stem+'.o')).read_bytes()
    run([*ref,'-c',source,'-o','ref.o'],w)
    run([host,'driver.o','ref.o','-o','ref'],w);run(['./ref','edited'],w)
    (out/'edited.h').write_bytes(edited)
    shutil.copyfile(w/(stem+'.o'),out/'edited.o')
    (out/'original.h').write_bytes(original)

    (w/'boundary.c').write_text('int f(void){return 17;}\n')
    run([cozaic,'-c','boundary.c','-MMD'],w,settings=strict)
    saved=[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
    refused=[]
    literal_errors=[(s,0) for s in ('4294967296L','040000000000LU','4294967296LL','4294967296ULL','2147483648')]
    literal_errors+=[(s,1) for s in ('1lL','1Ulu','1LLuL','1LU.0','1L2','1LUname')]
    for snippet,msg,gcc_status in (
        *[(f'long f(void){{return {s};}}','integer literal outside 32-bit subset',ref_status)
          for s,ref_status in literal_errors],
        ('long f(void){return 08L;}', 'invalid digit in octal integer literal',1),
        ('long f(void){return -4294967296L;}', 'integer literal outside 32-bit subset',0),
        ('enum { A=1L };int f(void){return A;}', 'expected one integer or earlier enumerator',0),
        ('int d=1L;', 'expected scalar integer initializer',0),
        ('int f(void){int a[2L];return 0;}', 'expected constant array length',0),
        ('#define A 1L\nlong f(void){return A;}', 'macro value must be a single integer',0),
    ):
        (w/'boundary.c').write_text(snippet+'\n')
        negative=run([cozaic,'-c','boundary.c','-MMD'],w,expected=1,settings=strict)
        assert msg.encode() in negative.stderr and not negative.stdout
        assert saved==[(w/x).read_bytes() for x in ('boundary.o','boundary.d')]
        run([*ref,'-c','boundary.c','-o','ref-boundary.o'],w,expected=gcc_status)
        refused.append([snippet+'\n',msg])
    assert not list(w.rglob('.cozaic-*.tmp'))

record=dict(referenceGCC=version,literalForms=len(forms),valueAndTypeChecks=2*len(forms),
            alignCases=len(align_inputs),dfaCases=len(dfas),validMutations=controls,
            refused=refused,baselineDwordIdentical=bool(a.baseline),
            object=hashlib.sha256((out/(stem+'.o')).read_bytes()).hexdigest())
(out/'native.json').write_text(json.dumps(record,indent=2)+'\n')
print(json.dumps(record))

def full_hex(previous,tokenizer):
    bundle=out/'hex-literals'
    paths=['inc/limits.h','inc/features.h','inc/bits/alltypes.h','inc/bits/limits.h']
    headers={name:(root/'usr/include'/name[4:]).read_bytes() for name in paths}
    assert hashlib.sha256(headers[paths[0]]).hexdigest()=='d6fb743478f7a8dd27f057db844a806165709641b0d0e78fbf0cabf5c88f1e12'
    system=[*ref,'-nostdinc','-undef']
    seeds=b'''#ifndef __STDC_VERSION__
#define __STDC_VERSION__ 201112
#endif
#ifndef __STRICT_ANSI__
#define __STRICT_ANSI__ 1
#endif
'''
    use=b'''#include <limits.h>
long upper(void){return LONG_MAX;}
long lower(void){return LONG_MIN;}
unsigned long all(unsigned long x){return x^ULONG_MAX;}
'''
    base=seeds+use
    posix=seeds+b'#define _POSIX_SOURCE 1\n'+use
    driver=b'''long upper(void),lower(void);
unsigned long all(unsigned long);
int main(int argc,char **argv){(void)argv;
    long max=0x7fffffffffffffffL-(argc>1);
    unsigned long x=0x812345679abcdef0UL;
    return upper()!=max || lower()!=(-max-1) || all(x)!=(x^(2UL*max+1UL));
}
'''
    rows=[]
    def write(w,files):
        for path,data in files.items():
            f=w/path;f.parent.mkdir(parents=True,exist_ok=True);f.write_bytes(data)
    def setup(stem,src,extra,deps):
        w=bundle/stem
        files={'unit.c':src,**extra}
        write(w,files)
        row=dict(name=stem,inputs=list(files))
        opts=[]
        if deps is not None:
            opts=['-Iinc'];row.update(includeRoot='inc',deps=['unit.c',*deps])
        return w,row,opts
    def tokens(data,cwd):
        result=subprocess.run([tokenizer,'-fsyntax-only','-x','cpp-output','-Xclang','-dump-tokens','-'],
                              input=data,cwd=cwd,env=env,capture_output=True,check=True,timeout=10)
        lex=result.stderr.splitlines()
        assert lex and all(b'\tLoc=<' in line for line in lex),lex
        return [line.split(b'\t',1)[0] for line in lex if not line.startswith(b'eof ')]
    def accept(stem,src,extra=None,deps=None):
        w,row,opts=setup(stem,src,extra or {},deps)
        pp=[*opts,'-E','-P','unit.c']
        actual=run([cozaic,*pp],w,settings=strict).stdout
        oracle=run([*system,*pp],w).stdout
        observed=tokens(actual,w)
        assert observed==tokens(oracle,w),stem
        (w/'unit.i').write_bytes(actual)
        run([cozaic,*opts,'-c','unit.c','-MMD'],w,settings=strict)
        run([*system,*opts,'-c','unit.c','-o','gcc.o','-MMD','-MT','unit.o'],w)
        exact=('unit.o: '+' '.join(row.get('deps',row['inputs']))+'\n').encode()
        assert (w/'unit.d').read_bytes()==exact
        assert (w/'gcc.d').read_bytes().replace(b'\\\n',b' ').split()==exact.split()
        row.update(pp='unit.i',object='unit.o')
        rows.append(row)
        return w,row,len(observed)
    def link(w,name,args=()):
        for o in ('unit.o','gcc.o'):
            run([host,bundle/(name+'.o'),o,'-o','app-'+o],w)
            run(['./app-'+o,*args],w)
    write(bundle,{'limits-driver.c':driver})
    run([*ref,'-c','limits-driver.c'],bundle)
    for name,src,depends in [('base',base,paths[:-1]),('posix',posix,paths)]:
        w,row,count=accept(name,src,headers,depends)
        assert count==46
        keep=(w/'unit.o').read_bytes()
        before=run([previous,'-Iinc','-c','unit.c'],w,expected=1,settings=strict)
        location=8+(name=='posix')
        assert before.stderr==f'unit.c:{location}:25: error: integer literal outside 32-bit subset\n'.encode()
        assert (w/'unit.o').read_bytes()==keep
        link(w,'limits-driver')
        expanded=(w/'unit.i').read_bytes()
        val=expanded.index(b'0x7fffffffffffffffL')
        loc=dict(file='unit.c',line=location,column=25)
        row.update(locate=[val,val+18],locations=[loc,loc])
    stock=bundle/'posix'
    stock_object=(stock/'unit.o').read_bytes()
    dep=(stock/'unit.d').read_bytes()
    assert stock_object==(bundle/'base/unit.o').read_bytes()
    old=b'#define __LONG_MAX 0x7fffffffffffffffL'
    new=old.replace(b'ffL',b'feL')
    alltypes=paths[2]
    edit={**headers,alltypes:headers[alltypes].replace(old,new)}
    assert headers[alltypes].count(old)==1 and len(edit[alltypes])==len(headers[alltypes])
    changed,_,_=accept('edited',posix,edit,paths)
    assert (changed/'unit.o').read_bytes()!=stock_object
    link(changed,'limits-driver',['edited'])
    with tempfile.TemporaryDirectory(prefix='cozaic-hex-make-') as tmp:
        w=Path(tmp)
        write(w,{'unit.c':posix,**headers,'driver.c':driver})
        (w/'Makefile').write_text('''app: unit.o driver.o
	$(LINKER) -o $@ $^
unit.o: unit.c
	$(COZAIC) -Iinc -c $< -MMD
driver.o: driver.c
	$(REFERENCE) -c $< -o $@
-include unit.d
''')
        for f in w.rglob('*'):
            if f.is_file():os.utime(f,(1700000000,1700000000))
        cmd=[make,'-rR','--no-print-directory','app','COZAIC='+str(cozaic),
             'LINKER='+host,'REFERENCE='+' '.join(map(str,ref))]
        run(cmd,w);run(['./app'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()==stock_object and (w/'unit.d').read_bytes()==dep
        for f in ('app','unit.o','driver.o'):os.utime(w/f,(1700000001,1700000001))
        (w/alltypes).write_bytes(edit[alltypes]);os.utime(w/alltypes,(1700000002,1700000002))
        run([*cmd,'-q'],w,expected=1);run(cmd,w);run(['./app','edited'],w);run([*cmd,'-q'],w)
        assert (w/'unit.o').read_bytes()==(changed/'unit.o').read_bytes() and (w/'unit.d').read_bytes()==dep
        assert [(w/f).stat().st_mtime!=1700000001 for f in ('app','unit.o','driver.o')]==[True,True,False]

    # Test every retained/pending split, source-count boundaries and
    # suffix order/case. The reference independently checks types.
    magnitudes=['100000000','1abcdefabcdef','12aaa88d00fefe','12345abcdef6789',
                '7123456789abcdef','8123456789abcdef','0000000100000000',
                '0123456789abcdef','ffffffff7fffffff','ffffffff80000000','ffffffffffffffff']
    samples=[('0x' if i%2 else '0X')+m+suffixes[i%len(suffixes)] for i,m in enumerate(magnitudes)]
    samples+=['0x100000000ul','0xffffffffL','0x'+'0'*24+'7L']
    values=[int(n.rstrip('uUlL'),16) for n in samples]
    assert {max(0,len(format(v,'x'))-12) for v in values}=={0,1,2,3,4}
    rank='''int below_signed(long x){return x < 0x7fffffffffffffffL;}
int below_unsigned(long x){return x < 0x8000000000000000L;}
unsigned int low_only(void){return 0x1122334455667788UL;}
unsigned long hex_peer(unsigned long);
unsigned long argument(void){return hex_peer(0x8123456789abcdefUL);}
'''
    matrix=''.join(f'unsigned long payload_{i}(void){{return {s};}}\n' for i,s in enumerate(samples))+rank
    main=''.join(f'unsigned long payload_{i}(void);\n' for i in range(len(samples)))
    for s,v in zip(samples,values):
        ty='unsigned long' if 'u' in s.lower() or v>=2**63 else 'long'
        main+=f'_Static_assert(_Generic({s},{ty}:1,default:0),"literal type");\n'
    main+='''int below_signed(long),below_unsigned(long);
unsigned int low_only(void);
unsigned long argument(void);
unsigned long hex_peer(unsigned long x){return x^0x1000000000000000UL;}
int main(void){
    if(below_signed(-1L)!=1 || below_unsigned(-1L)!=0)return 1;
    if(argument()!=0x9123456789abcdefUL || low_only()!=0x55667788U)return 2;
'''
    main+=''.join(f'if(payload_{i}()!=0x{v:x}UL)return 3;\n' for i,v in enumerate(values))+'return 0;}\n'
    w,_,_=accept('matrix',matrix.encode())
    write(bundle,{'matrix-driver.c':main.encode()})
    run([*ref,'-c','matrix-driver.c'],bundle)
    link(w,'matrix-driver')
    raw,sections,symbols,relocs=read_et_rel(w/'unit.o')
    text=next(s for s in sections if s['name']=='.text')
    code=section_bytes(raw,text)
    decoded=decode_text(w/'unit.o',code)
    syms={f['name']:f for f in symbols}
    def one_mov(name,shape):
        hits=[at for at,(width,_) in decoded.items() if includes(syms[name],at,width)
              and code[at:at+width]==shape]
        assert len(hits)==1,(name,shape.hex(),hits)
    for i,v in enumerate(values):
        if v<=0xffffffff:shape=b'\xb8'+v.to_bytes(4,'little')
        elif v>=0xffffffff80000000:shape=b'\x48\xc7\xc0'+(v&0xffffffff).to_bytes(4,'little')
        else:shape=b'\x48\xb8'+v.to_bytes(8,'little')
        one_mov(f'payload_{i}',shape)
    one_mov('low_only',bytes.fromhex('b8 88 77 66 55'))
    assert len(relocs)==1
    offset,info,addend=relocs[0]
    assert info&0xffffffff==4 and symbols[info>>32]['name']=='hex_peer' and addend==-4
    assert includes(syms['argument'],offset-1,5) and code[offset-1]==0xe8

    def reject(stem,marked,reason,ref_status=0):
        k=marked.index(b'@')
        line=marked[:k].count(b'\n')+1
        col=k-marked.rfind(b'\n',0,k)
        w,row,opts=setup(stem,marked.replace(b'@',b''),{},None)
        write(w,{'unit.o':stock_object,'unit.d':dep})
        bad=run([cozaic,*opts,'-c','unit.c','-MMD'],w,expected=1,settings=strict)
        assert not bad.stdout and bad.stderr==f'unit.c:{line}:{col}: error: {reason}\n'.encode(),(stem,bad.stderr)
        assert (w/'unit.o').read_bytes()==stock_object and (w/'unit.d').read_bytes()==dep
        assert not list(w.glob('.cozaic-*.tmp'))
        run([*system,'-fsyntax-only','unit.c'],w,expected=ref_status)
        row.update(phase='object',error=dict(file='unit.c',line=line,column=col,reason=reason))
        rows.append(row)
    refusal='integer literal outside 32-bit subset'
    for tag,text,status in [
        ('missing-L',b'0x100000000',0),('only-U',b'0x100000000u',0),
        ('ULL',b'0x00000000100000000ULL',0),('LL',b'0x00000000100000000LL',0),
        ('over-64',b'0x10000000000000000L',1),('extra-zero',b'0x00000000100000000L',0),
        ('adjacent-name',b'0x100000000Lx',1),('adjacent-dot',b'0x100000000L.0',1),
        ('adjacent-digit',b'0x100000000L1',1),('exponent-tail',b'0x10000000E+1L',1)]:
        reject(tag,b'long f(void){return @'+text+b';}\r\n',refusal,status)
    reject('word-global',b'unsigned int x=@0x1ffffffffL;\n','expected scalar integer initializer')
    reject('wide-global',b'long @x=0x100000000L;\n','only int/unsigned scalar global data is supported')
    reject('enum',b'enum E {Name=@0x100000000L};int f(void){return 0;}\n',
           'expected one integer or earlier enumerator',1)
    reject('array-expr',b'int f(void){int a[@0x100000000L>>32];return 0;}\n','expected constant array length')
    # Short, ordinary malformed-name controls exercise the two exact
    # takes that guarantee the payload view never feeds a name reader.
    reject('tag-take',b'struct Good {int a,b;};struct @0x155550000L x;\n','expected pair struct tag',1)
    reject('member-take',b'struct Good {int a,b;};int f(void){struct Good s={1,2};return s. @0x155550000L;}\n',
           'expected pair member name',1)
    semis=b';'*(47999-11)
    cap=b'unsigned long cap(void){\n'+semis+b'\nreturn 0x100000000UL;'
    accept('token-last-slot',cap+b'}\n')
    reject('token-past-last-slot',cap+b';@}\n','token capacity exceeded')
    (bundle/'manifest.json').write_text(json.dumps(rows,indent=2)+'\n')
    print(f'PASS {len(rows)} full-width hex cases; pristine limits ABI, rank twins, and exact MOV shapes')

if a.hex_baseline:
    assert a.tokenizer, '--hex-baseline requires --tokenizer'
    full_hex(a.hex_baseline.resolve(),a.tokenizer.resolve())
