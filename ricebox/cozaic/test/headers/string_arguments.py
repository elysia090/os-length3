#!/usr/bin/env python3
"""Check ordinary literal arguments, the pinned callback, and the exact CPP/ELF boundary."""
from argparse import ArgumentParser
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text

p = ArgumentParser(description=__doc__)
for key in ('compiler','baseline','reference-root','tokenizer','results'):
    p.add_argument('--'+key, type=Path, required=True)
a = p.parse_args()
cli, old, root, tokenizer, out = (v.resolve() for v in
    (a.compiler,a.baseline,a.reference_root,a.tokenizer,a.results))
env = {**os.environ, 'LC_ALL':'C', 'SOURCE_DATE_EPOCH':'1700000000'}
for v in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT','MAKEFLAGS','MAKEFILES',
          'MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES'):
    env.pop(v,None)
empty = {**env,'PATH':''}
gcc,make = (root/'usr/bin'/k for k in ('gcc','make'))
linker = env.get('CC_LINKER','cc')
cdecl = [ '-c','-MMD','unit.c' ]
ppflags = [ '-E','-P','unit.c' ]
quote_failure = 'character outside limited-C token grammar'
spelling_failure = 'unsupported or unterminated ordinary string literal'
capacity_failure = 'module exceeds output capacity'
manifest, links, coverage = [], [], {}

def digest(data):
    return sha256(data).hexdigest()

def write(d,files):
    d.mkdir(parents=True,exist_ok=True)
    for name, data in files.items():
        (d/name).write_bytes(data)

def run(cmd,d=out,*,status=0,options=env):
    d.mkdir(parents=True,exist_ok=True)
    r = subprocess.run([str(v) for v in cmd],cwd=d,env=options,capture_output=True,timeout=30)
    assert status is None or r.returncode==status,(cmd,d,r.returncode,r.stdout,r.stderr)
    return r

def diag(data):
    m = re.fullmatch(r'([^:]+):(\d+):(\d+): error: ([^\n]+)\n',data.decode())
    assert m,data
    return dict(file=m[1],line=int(m[2]),column=int(m[3]),reason=m[4])

def cpp_tokens(d,text):
    write(d,{'tokens.i':text})
    tok = run([tokenizer,'-x','cpp-output','-fsyntax-only','-Xclang','-dump-tokens','tokens.i'],d).stderr.splitlines()
    assert all(b'\tLoc=<' in row for row in tok),tok[:3]
    return [row.split(b'\t',1)[0] for row in tok if not row.startswith(b'eof ')]

def compiled(name, files, *, archived=False, loc=None, expected_tokens=None):
    d = out/name
    write(d,files)
    pp = run([cli,*ppflags],d,options=empty).stdout
    if archived:
        assert pp==run([old,*ppflags],d,options=empty).stdout
        first = run([old,*cdecl],d,status=1,options=empty)
        assert not first.stdout and not list(d.glob('unit.[od]'))
        write(d,{'old.err':first.stderr})
    if expected_tokens is not None:
        gt=cpp_tokens(d,run([*ref,*ppflags],d).stdout)
        assert len(gt)==expected_tokens and cpp_tokens(d,pp)==gt
    run([cli,*cdecl],d,options=empty)
    deps=('unit.o: '+' '.join(files)+'\n').encode()
    assert (d/'unit.d').read_bytes()==deps
    write(d,{'unit.i':pp})
    row=dict(name=name,inputs=list(files),pp='unit.i',object='unit.o')
    if loc:
        file,line,column=loc
        row.update(locate=[pp.index(b'"')],locations=[dict(file=file,line=line,column=column)])
    manifest.append(row)
    return (d/'unit.o').read_bytes()

def negative(name,files,*,reason=None,previous=False,expected=None,phase='object',keep=True):
    d=out/name
    write(d,files)
    args=ppflags if phase=='pp' else cdecl
    if keep:
        write(d,{'unit.o':hold,'unit.d':held_dep})
    r=run([cli,*args],d,status=1,options=empty)
    assert not r.stdout
    actual=diag(r.stderr)
    if reason:assert actual['reason']==reason,(name,actual)
    if expected:assert actual==expected,(name,actual,expected)
    if previous:
        first=run([old,*args],d,status=1,options=empty)
        assert first.stderr==r.stderr and not first.stdout,(name,first.stderr,r.stderr)
    if keep:
        assert (d/'unit.o').read_bytes()==hold and (d/'unit.d').read_bytes()==held_dep,name
    else:assert not list(d.glob('unit.[od]')),name
    assert not list(d.glob('.cozaic-*.tmp')),name
    write(d,{'new.err':r.stderr})
    manifest.append(dict(name=name,inputs=list(files),phase=phase,error=actual))
    return actual

version=run([gcc,'-dumpfullversion']).stdout.strip().decode()
target=run([gcc,'-dumpmachine']).stdout.strip().decode()
assert (version,target)==('16.2.0','x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref=[gcc,f'--sysroot={root}',f'-B{root}/usr/libexec/gcc/{target}/{version}/',f'-B{root}/usr/bin/',
     '-std=c11','-pedantic-errors','-Wall','-Wextra','-Werror','-march=x86-64']

otter=(here.parents[2]/'otter/src/otter.c').read_bytes()
assert digest(otter)=='e591e6b5540079198f580537b9ed6536a9f06d7ae9659fca173ffde413fbbe28'
fragment=b''.join(otter.splitlines(keepends=True)[210:214])
assert len(fragment)==100 and digest(fragment)=='e0087bc7f288c9f329db1b8b232352eaacd80e0c2d96148af418abb68167ffc7'
prefix=(b'typedef unsigned char u8;\ntypedef unsigned int u32;\ntypedef unsigned long u64;\n'
        b'void say(const char *);\nvoid say_n(const u8 *,u64);\n')
export=b'void line_entry(const u8 *s,u64 n,u32 k){line_described(s,n,k);}\n'
original=prefix+fragment+export
assert len(original)==296 and digest(original)=='2f56153ebf700362b0e11e0d7ab90ba4a595e9ebf38f3177521cd188229bbef7'
edit=original.replace(b'\\n       ',b'\\t       ')
assert len(edit)==len(original) and sum(x!=y for x,y in zip(original,edit))==1
crlf=lambda b:b.replace(b'\n',b'\r\n')
header=lambda b:{'unit.c':b'#include "line.h"\n','line.h':crlf(b)}
held_dep=b'unit.o: deliberately-held.h\n'
hold_source=(prefix+original[len(prefix):].replace(b'void line_entry(',b'void line_entry(const char *p,')
       .replace(b'static void line_described(',b'static void line_described(const char *p,')
       .replace(b'"\\n       "',b'p').replace(b'line_described(s,n,k)',b'line_described(p,s,n,k)'))
hold=compiled('hold',{'unit.c':hold_source})
run([old,*cdecl,'-o','old.o'],out/'hold',options=empty)
assert (out/'hold/old.o').read_bytes()==hold
authentic=compiled('original',{'unit.c':original},archived=True,loc=('unit.c',7,14),expected_tokens=91)
assert (out/'original/old.err').read_bytes()==b'unit.c:7:14: error: '+quote_failure.encode()+b'\n'
assert compiled('quoted',header(original),archived=True,loc=('line.h',7,14),expected_tokens=91)==authentic
assert (out/'quoted/old.err').read_bytes()==b'line.h:7:14: error: '+quote_failure.encode()+b'\n'
edited=compiled('edited',header(edit),loc=('line.h',7,14),expected_tokens=91)
assert edited!=authentic

bridge=b'''void note(const char *);
void compare_strings(const char *,const char *);
void seventh(int,int,int,int,int,int,const char *);
int measure(const char *);
void report(int,const char *);
const int literal_constant=41;
extern int literal_external;
static void pass(const char *p){note(p);}
int string_bridge(int k){
    if(k){compare_strings("", ESCAPES);pass("hi{)");}else pass("lo");
    for(int i=0;i<2;note("loop"),++i){note("body");}
    seventh(11,22,33,44,55,66,"stack");
    report(measure("inner"),"outer");
    return literal_constant+literal_external;
}
'''.replace(b'ESCAPES',rb'''"\"\\\?\a\b\f\n\r\t\v\'"''')
bridge_object=compiled('bridge',{'unit.c':bridge})
simple=bytes([34,92,63,7,8,12,10,13,9,11,39,0])

def literal_object(d, *, expected_data, refs=None, named=(), have_local=0):
    obj,sections,syms,rela=read_et_rel(d/'unit.o')
    assert [s['name'] for s in sections]==['','.text','.rela.text','.symtab','.strtab','.data',
           '.rodata','.note.GNU-stack','.shstrtab']
    text,rodata,symtab=(sections[k] for k in (1,6,3))
    txt,rows=section_bytes(obj,text),section_bytes(obj,rodata)
    assert rows==expected_data and rodata['flags']==2,(d.name,rows,expected_data)
    if not rows:
        assert not any(s['type']==3 and s['section']==6 for s in syms)
        return []
    index=2+have_local
    assert symtab['info']==index+1
    assert syms[index]==dict(name='',bind=0,type=3,section=6,value=0,size=0),syms
    assert sum(s['type']==3 and s['section']==6 for s in syms)==1
    assert all(s['bind']==0 and s['type']==2 for s in syms[2:index])
    assert [s['name'] for s in syms if s['bind']==1]==list(named),syms
    inst=decode_text(d/'unit.o',txt)
    seen=[]
    for at, info, addend in rela:
        symbol,kind=info>>32,info&0xffffffff
        assert 0<=at<=len(txt)-4 and txt[at:at+4]==b'\0'*4
        if kind==2:
            assert symbol==index and 0<=addend+4<len(rows)
            assert txt[at-3:at]==b'\x48\x8d\x05' and inst[at-3][0]==7
            seen.append((kind,addend+4))
        else:
            assert kind in (4,9) and addend==-4 and syms[symbol]['bind']==1
            if kind==4:assert txt[at-1]==0xe8 and inst[at-1][0]==5
            seen.append((kind,syms[symbol]['name']))
    if refs is not None:assert seen==refs,(d.name,seen,refs)
    return seen

payload=b'\n'+b' '*7+b'\0'
auth_names=('say','say_n','line_entry')
for k,data in [('original',payload),('quoted',payload),('edited',b'\t'+payload[1:])]:
    literal_object(out/k,expected_data=data,refs=[(2,0),(4,'say'),(4,'say_n')],
                   named=auth_names,have_local=1)
    obj,sec,syms,rela=read_et_rel(out/k/'unit.o')
    by_name={s['name']:s for s in syms}
    f=by_name['line_entry']
    txt=section_bytes(obj,sec[1])
    inst=decode_text(out/k/'unit.o',txt)
    private=[at for at in inst if f['value']<=at<f['value']+f['size'] and
             inst[at][0]==5 and txt[at]==0xe8 and at+1 not in [r[0] for r in rela]]
    assert len(private)==1 and private[0]+5+int.from_bytes(txt[private[0]+1:private[0]+5],'little',signed=True)==by_name['line_described']['value']

ordered=[b'\0',simple,b'hi{)\0',b'lo\0',b'body\0',b'loop\0',b'stack\0',b'inner\0',b'outer\0']
data=(41).to_bytes(4,'little')+b''.join(reversed(ordered))
offsets=[len(data)-sum(map(len,ordered[:i+1])) for i in range(len(ordered))]
bridge_refs=[(4,'note'),(2,offsets[0]),(2,offsets[1]),(4,'compare_strings'),
             (2,offsets[2]),(2,offsets[3]),(2,offsets[4]),(4,'note'),
             (2,offsets[5]),(4,'note'),(2,offsets[6]),(4,'seventh'),
             (2,offsets[7]),(4,'measure'),(2,offsets[8]),(4,'report'),
             (9,'literal_constant'),(9,'literal_external')]
literal_object(out/'bridge',expected_data=data,refs=bridge_refs,
               named=('note','compare_strings','seventh','measure','report','string_bridge','literal_constant','literal_external'),
               have_local=1)

# Direct source, expansion edges, generated tokens, and unchanged
# legacy refusals. Relocated quote origin is checked independently
# of the compiler error string wherever the predecessor had it.
def program(defs, arg):
    return ('void say(const char *p);\n'+defs+'void probe(void) { say('+arg+'); }\n').encode()

cases=[]
q='"seed"'
for pref in ('L','u','U','u8'):
    d='#define '+pref
    lit=pref+q
    for name, defs, actual, tag in (
        ('raw','',lit,'prefix'),
        ('empty',d+'\n',lit,'fix'),
        ('integer',d+' 17\n',lit,'fix'),
        ('compact',d+' (17)\n',lit,'fix'),
        ('empty-white',d+'\n',pref+' '+q,'payload'),
        ('empty-comment',d+'\n',pref+'/**/'+q,'payload'),
        ('body',d+'\n#define W() '+lit+'\n','W()','prefix'),
        ('argument',d+'\n#define I(x) x\n','I('+lit+')','prefix'),
        ('forward',d+'\n#define I(x) x\n#define F(x) I(x)\n','F('+lit+')','prefix'),
        ('stringify',d+'\n#define S(x) #x\n','S('+lit+')','payload'),
        ('paste',d+'\n#define CAT(a,b) a ## b\n','CAT('+pref+','+q+')','prefix'),
        ('placemarker',d+'\n#define CAT(a,b) a %:%: b\n','CAT(,'+lit+')','prefix'),
        ('object',d+'\n#define S '+lit+'\n','S','pp-refuse'),
        ('alias','#define P '+pref+'\n','P'+q,'outside'),
        ('value-edge','#define W() '+pref+'\n','W()'+q,'outside'),
        ('source-edge','#define W() '+q+'\n',pref+'W()','outside'),
        ('spliced',d+'\n',pref+'\\\n'+q,'continued-prefix'),
    ):
        payload=lit.encode()+b'\0' if name=='stringify' else b'seed\0'
        cases.append((pref+'-'+name,program(defs,actual),tag,payload))
cases.extend((
    ('wide-char',b'int probe(void) { return L\'a\'; }\n','legacy',None),
    ('wide-char-empty',b'#define L\nint probe(void) { return L\'a\'; }\n','wide-prefix',None),
    ('wide-char-compact',b'#define L (17)\nint probe(void) { return L\'a\'; }\n','wide-prefix',None),
    ('ordinary-object',program('#define S "seed"\n','S'),'payload',b'seed\0'),
    ('escaped-object',program('#define S "\\nseed"\n','S'),'pp-refuse',None),
    ('escaped-function',program('#define W() "\\nseed"\n','W()'),'payload',b'\nseed\0'),
    ('empty-literal',program('','""'),'payload',b'\0'),
    ('two-literals',program('','"ab" "cd"'),'outside',None),
    ('two-function',program('#define W() "ab" "cd"\n','W()'),'outside',None),
    ('quoted-tail-prefix',program('#define P L\n#define W P "seed"\n','W'),'outside',None),
    ('quoted-tail-tape',program('#define P L\n#define W P "seed"\n#define I(a) a\n','I(W)'),'outside',None),
    ('quoted-tail-two',program('#define P "more"\n#define W P "seed"\n','W'),'outside',None),
    ('digit-escape',program('','"\\0ab"'),'outside',None),
    ('gap-at-tape',program('#define E\n#define I(a,b) a E b\n','I(L,"seed")'),'outside',None),
    ('other-identifier',program('#define Lx\n','Lx"seed"'),'payload',b'seed\0'),
    ('spliced-in-quote',program('','"se\\\ned"'),'continued-payload',b'seed\0'),
))
assert 2*len(cases)==168
for name, source, tag, payload in cases:
    for ending in ('lf','crlf'):
        case='pp-'+name+'-'+ending
        files={'unit.c':b'#include "leaf.h"\n','leaf.h':source if ending=='lf' else crlf(source)}
        d=out/case
        write(d,files)
        gate=[cli,*ppflags]
        new=run(gate,d,options=empty,status=1 if tag=='pp-refuse' else 0)
        continued=tag.startswith('continued-')
        prev=run([old,*ppflags],d,options=empty,status=1 if continued else new.returncode)
        write(d,{'old.i':prev.stdout})
        refs=run([*ref,*ppflags],d).stdout
        if tag=='pp-refuse':
            assert prev.stderr==new.stderr and not new.stdout
            negative(case,files,previous=True,phase='pp')
            continue
        assert not new.stderr
        write(d,{'unit.i':new.stdout})
        if continued:
            assert not prev.stdout and b'line splicing' in prev.stderr
        elif tag in ('fix','wide-prefix'):
            assert not prev.stderr
            assert new.stdout!=prev.stdout and cpp_tokens(d,prev.stdout)!=cpp_tokens(d,refs)
        else:assert not prev.stderr and new.stdout==prev.stdout,(case,new.stdout,prev.stdout)
        assert cpp_tokens(d,new.stdout)==cpp_tokens(d,refs),case
        if tag=='legacy':
            legacy=run([old,*cdecl,'-o','old.o'],d,options=empty,status=None)
            result=run([cli,*cdecl],d,options=empty,status=legacy.returncode)
            assert result.stderr==legacy.stderr and not result.stdout
            if result.returncode==0:
                assert (d/'unit.o').read_bytes()==(d/'old.o').read_bytes()
                manifest.append(dict(name=case,inputs=list(files),pp='unit.i',object='unit.o'))
            else:
                manifest.append(dict(name=case,inputs=list(files),pp='unit.i'))
                negative(case,files,expected=diag(legacy.stderr),previous=False)
        elif tag in ('payload','continued-payload'):
            run([*ref,'-c','unit.c','-o','gcc.o'],d)
            compiled(case,files)
            literal_object(d,expected_data=payload,refs=[(2,0),(4,'say')],named=('say','probe'))
        else:
            pp_row=dict(name=case,inputs=list(files),pp='unit.i')
            if tag in ('prefix','fix'):
                expect=diag(run([old,*cdecl],d,options=empty,status=1).stderr)
                assert expect['reason']==quote_failure
                if tag=='fix' or name.endswith('-raw'):
                    pp_row.update(locate=[new.stdout.index(b'"')],locations=[dict(
                        (k,v) for k,v in expect.items() if k!='reason')])
                negative(case,files,expected=expect)
            else:negative(case,files,reason=quote_failure if tag=='continued-prefix' else None)
            manifest.append(pp_row)
        coverage[tag]=coverage.get(tag,0)+1
assert coverage=={'prefix':48,'fix':24,'payload':32,'outside':38,'legacy':2,
                  'wide-prefix':4,'continued-prefix':8,'continued-payload':2},coverage

cli_wire=out/'argv'
write(cli_wire,{'unit.c':program('','L"seed"')})
for opt in ('-DL=','-DL=17'):
    expected=run([*ref,opt,*ppflags],cli_wire).stdout
    result=run([cli,opt,*ppflags],cli_wire,options=empty).stdout
    assert cpp_tokens(cli_wire,result)==cpp_tokens(cli_wire,expected)
    assert result!=run([old,opt,*ppflags],cli_wire,options=empty).stdout
    assert diag(run([cli,opt,*cdecl],cli_wire,status=1,options=empty).stderr)['reason']==quote_failure

# Compile-only negative. These do not execute invalid C or an
# address outside the admitted storage/runtime contract.
ctx=(
 ('wrong-nominal',b'void take(const unsigned char*);void f(void){take("x");}'),
 ('missing-formal',b'void take(void);void f(void){take("x");}'),
 ('late-formal',b'void f(void){take("x");}void take(const char*);'),
 ('grouped',program('','("x")')),
 ('arithmetic',program('','"x"+1')),
 ('postfix',program('','"x"[0]')),
 ('concat',program('','"x""y"')),
 ('deref',b'int f(void){return *"x";}'),
 ('bare',b'void f(void){"x";}'),
 ('ret',b'int f(void){return "x";}'),
 ('late-context',b'void say(const char *);int f(void){say("ok");return "x"[0];}'),
 ('non-value-macro',b'#define S(x) #x\nint f(void){return S(alpha);}\n'),
 ('macro-index',b'#define S "code"\nint f(void){return S[0];}\n'),
 ('auto',b'void f(void){int x="x";}'),
 ('at-global',b'int x="x";'),
 ('unknown-call',b'void f(void){not_declared("x");}'),
 ('varargs',b'void var(int,...);void f(void){var(1,"x");}'),
)
raw_bad=[]
for name,source in ctx:
    expected=(quote_failure if name in ('wrong-nominal','missing-formal','late-formal',
        'grouped','arithmetic','postfix','concat','bare','ret','late-context','non-value-macro','macro-index','auto') else None)
    actual=negative(name,{'unit.c':source},reason=expected,previous=name in ('non-value-macro','macro-index'))
    if name in ('arithmetic','late-context'):
        at=source.index(b'"x"')
        raw_bad.append(dict(name=name,text=source.decode(),at=at,why=actual['reason']))
for name,text in (
    ('numeric-octal',r'"\0"'),('numeric-hex',r'"\x41"'),('not-simple',r'"\q"'),
    ('ucn',r'"\u0041"'),('raw-tab','"\t"'),('unclosed','"x'),
    ('literal-esc-end','"x\\'),
):
    source=program('',text)
    actual=negative(name,{'unit.c':source},reason=spelling_failure)
    raw_bad.append(dict(name=name,text=source.decode(),at=source.index(b'"'),why=actual['reason']))
for mode, cvt in [('lf',lambda b:b),('crlf',crlf)]:
    source=program('#define O(x) "pre\\\npost"\n','O(0)')
    direct=compiled('inline-quote-'+mode,{'unit.c':cvt(program('','"prepost"'))})
    assert compiled('continued-quote-'+mode,{'unit.c':cvt(source)})==direct
    inactive=program('#if 0\n#define O(x) "pre\\\npost"\n#endif\n','"prepost"')
    assert compiled('masked-continued-quote-'+mode,{'unit.c':cvt(inactive)})==direct
    direct=compiled('inline-trigraph-'+mode,{'unit.c':cvt(program('','"x#y"'))})
    assert compiled('translated-quote-'+mode,{'unit.c':cvt(program('','"x??=y"'))})==direct
trigraph_file=program('',r'"x\?\?=y"')
dense_object=compiled('raw-equivalent',{'unit.c':trigraph_file})
literal_object(out/'raw-equivalent',expected_data=b'x??=y\0',refs=[(2,0),(4,'say')],named=('say','probe'))

for rows in (47998,47999):
    source=b';'*rows+b'L"x"\n'
    actual=negative('prefix-cap-'+str(rows),{'unit.c':source},previous=True)
    expect=(rows+1, 'token capacity exceeded') if rows==47999 else (rows+2,quote_failure)
    assert (actual['column'],actual['reason'])==expect
    raw_bad.append(dict(name='prefix-cap-'+str(rows),text=source.decode(),at=expect[0]-1,why=expect[1]))

def widest(n):
    return program('','"'+('x'*(n-2))+'"')
assert compiled('spelling-fit',{'unit.c':widest(65535)})
assert next(s['size'] for s in read_et_rel(out/'spelling-fit/unit.o')[1] if s['name']=='.rodata')==65534
too_long=widest(65536)
actual=negative('spelling-over',{'unit.c':too_long},reason='token capacity exceeded')
raw_bad.append(dict(name='spelling-over',text=too_long.decode(),at=too_long.index(b'"'),why=actual['reason']))

def repeated(n):
    return b'void say(const char *);\nvoid probe(void) {\n'+b'say("a");\n'*n+b'}\n'
# Only changes in this axis are repeated ordinary successfully parsed
# calls. Actual serialization and no immutable output, not an estimate.
lo,hi=100,8000
d=out/'cap-search'
while lo+1<hi:
    m=(lo+hi)//2
    write(d,{'unit.c':repeated(m)})
    r=run([cli,*cdecl],d,options=empty,status=None)
    if r.returncode:
        assert diag(r.stderr)['reason']==capacity_failure
        hi=m
    else:lo=m
cap_fit=compiled('serialize-fit',{'unit.c':repeated(lo)})
assert 512*1024-80<len(cap_fit)<=512*1024
late=negative('serialize-over',{'unit.c':repeated(hi)},reason=capacity_failure)
assert late['column']==1 and late['line']==1

# Execute only validated objects against separate typed reference
# units (the C harness assumes these literal extents).
driver=(here/'string_argument_driver.c').read_bytes()
write(out,{'driver.c':driver})
expect_original=b'108 bounded line_described order, string and view checks\n'
expect_bridge=b'256 read-only string lifetime, data-reloc and stack checks\n'
for opt in (0,2):
    for is_bridge in (False,True):
        d=f'bridge{opt}.o' if is_bridge else f'driver{opt}.o'
        flags=['-DSTRING_BRIDGE'] if is_bridge else []
        run([*ref,f'-O{opt}',*flags,'-c','driver.c','-o',d])
for name in ('original','quoted','edited','bridge'):
    d=out/name
    truth=expect_bridge if name=='bridge' else expect_original
    args=['edited'] if name=='edited' else []
    for opt in (0,2):
        run([*ref,f'-O{opt}','-c','unit.c','-o',f'gcc{opt}.o'],d)
    for source_obj in ('unit.o','gcc0.o','gcc2.o'):
        for opt in (0,2):
            driver_obj=f'bridge{opt}.o' if name=='bridge' else f'driver{opt}.o'
            for placement in ('pie','no-pie'):
                app=d/(source_obj+f'-{opt}-{placement}')
                run([linker,'-'+placement,out/driver_obj,d/source_obj,'-o',app],d)
                result=run([app,*args],d)
                assert result.stdout==truth and not result.stderr
                if name=='edited':
                    negative_payload=run([app],d,status=1)
                    assert not negative_payload.stdout and not negative_payload.stderr
                if source_obj=='unit.o':
                    links.append(dict(name=name,driver=driver_obj,placement=placement,args=args,status=0))
                    if name=='edited':links.append(dict(name=name,driver=driver_obj,placement=placement,args=[],status=1))

# Same source path and same-length literal change; a genuine .d
# prerequisite selects only its consumer, not a neighboring object.
d=out/'make'
write(d,{**header(original),'peer.c':b'int independent(int x){return x+1;}\n',
         'driver.o':(out/'driver2.o').read_bytes(),
         'Makefile':b'''all: verify
verify: unit.o peer.o driver.o
	$(LD) $^ -o $@
%.o: %.c
	$(CC) -MMD -c $<
-include unit.d peer.d
'''})
cmd=[make,'--no-print-directory',f'CC={cli}',f'LD={linker}']
first=run(cmd,d).stdout
assert b'-c unit.c' in first and b'-c peer.c' in first
deps=b'unit.o: unit.c line.h\n'
assert (d/'unit.d').read_bytes()==deps and (d/'unit.o').read_bytes()==authentic
assert run([d/'verify'],d).stdout==expect_original
assert b'Nothing to be done' in run(cmd,d).stdout
peer=(d/'peer.o').read_bytes()
peer_mtime=(d/'peer.o').stat().st_mtime_ns
for text,obj,args in [(edit,edited,['edited']),(original,authentic,[])]:
    write(d,{'line.h':crlf(text)})
    run([*cmd,'-q'],d,status=1)
    result=run(cmd,d).stdout
    assert b'-c unit.c' in result and b'-c peer.c' not in result and b'-o verify' in result
    assert (d/'peer.o').read_bytes()==peer and (d/'peer.o').stat().st_mtime_ns==peer_mtime
    assert (d/'unit.o').read_bytes()==obj and (d/'unit.d').read_bytes()==deps
    assert run([d/'verify',*args],d).stdout==expect_original
    if args:assert not run([d/'verify'],d,status=1).stdout
    run([*cmd,'-q'],d)
    assert b'Nothing to be done' in run(cmd,d).stdout

# Keep focused predecessor artifact/no-section-symbol attested for raw
# calls after optional serialization failure before the reused restore.
assert literal_object(out/'hold',expected_data=b'')==[]
raw=dict(early=raw_bad,late=dict(name='serialize-over',at=0,why=late['reason']),
         phase4=dict(text=program('','"x??=y"').decode(),objectSHA=digest(dense_object)))
report=dict(originalBytes=len(original),sourceSHA=digest(fragment),tokens=91,
            objectSHA=digest(authentic),editedSHA=digest(edited),bridgeSHA=digest(bridge_object),
            heldSHA=digest(hold),payloadBytes=9,bridgeRela=len(bridge_refs),prefixCases=168,
            correctedPrefixCases=24,rawEarly=len(raw_bad),fitCount=lo,overCount=hi,
            fitOutputBytes=len(cap_fit),selectiveMake=True,fixtures=len(manifest),workerLinks=len(links))
for name,obj in [('manifest',manifest),('links',links),('raw',raw),('native',report)]:
    write(out,{name+'.json':(json.dumps(obj,indent=2)+'\n').encode()})
write(out,{'original.stdout':expect_original,'bridge.stdout':expect_bridge})
print(json.dumps(report))
