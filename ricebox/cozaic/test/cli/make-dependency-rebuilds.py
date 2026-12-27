#!/usr/bin/env python3
import argparse, hashlib, json, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path
p=argparse.ArgumentParser()
p.add_argument('--compiler',required=True)
p.add_argument('--results', required=True)
o=p.parse_args()
runner=Path(o.compiler).resolve()
out=Path(o.results).resolve()
src=Path(__file__).parent.parent/'fixtures/source'
out.mkdir(parents=True,exist_ok=True)
temp = tempfile.TemporaryDirectory(prefix='cozaic-header-test-')
case=Path(temp.name)/'make'
shutil.copytree(src,case)
def run(*argv,check=True):
 r=subprocess.run(argv,cwd=case,encoding='utf8',capture_output=True)
 if check and r.returncode: raise RuntimeError(r.stderr)
 return r
def observed(*argv,check=True): return run(*argv,check=check).stdout
def sh(f): return hashlib.sha256((case/f).read_bytes()).hexdigest()
cmd=['make','--no-print-directory','COZAIC='+str(runner)]
work=['app','driver.o','other.o','main.o']
r={}
r['cold']=observed(*cmd)
r['first']=observed('./app').strip()
assert r['first']=='22 3',r
assert (case/'main.d').read_text()=='main.o: main.c local/defs.h local/deep/params.h\n'
first=sh('main.o')
shutil.copy(case/'main.o',out/'main-before.o')
shutil.copy(case/'other.o',out/'other.o')
r['deps']=(case/'main.d').read_text().strip()
times={f:(case/f).stat().st_mtime_ns for f in work}
r['noOp']=observed(*cmd)
assert {f:(case/f).stat().st_mtime_ns for f in work}==times,r
time.sleep(.05)
(case/'local/deep/params.h').write_text('#define SCALE 4u\n')
r['edit']=observed(*cmd)
assert {f for f in work if (case/f).stat().st_mtime_ns!=times[f]}=={'main.o','app'}
r['second']=observed('./app').strip()
assert r['second']=='44 3' and sh('main.o')!=first,r
shutil.copy(case/'main.o',out/'main-after.o')
checks=[
 ('system','#include <stdio.h>\nunsigned a(void){return 0u;}\n', 'only quoted'),
 ('escaping','#include "../local/defs.h"\nunsigned a(void){return 0u;}\n','within the root'),
 ('function','#define PICK(x,...) (x)\nunsigned a(void){return PICK(1u);}\n','C11 variadic macro requires an explicit variable argument'),
 ('condition','#if 1 <<= 2\n#endif\nunsigned a(void){return 0u;}\n','unsupported conditional expression token'),
 ('missing','#include "none.h"\nunsigned a(void){return 0u;}\n','open local source'),
 ('cycle','#include "cycle.h"\nunsigned a(void){return 0u;}\n','include cycle'),
 ('broken','#include "broken.h"\nunsigned a(void){return 0u;}\n','broken.h:2:'),
 ('symlink','#include "link.h"\nunsigned a(void){return 0u;}\n','open local source'),
 ('splice','#define NAME 1 \\\n','line splicing requires a continued line'),
]
(case/'cycle.h').write_text('#include "cycle.h"\n')
(case/'broken.h').write_text('#define OK 11u\nunsigned broken(void){return X;}\n')
(case/'link.h').symlink_to('local/defs.h')
canonical=[sh('main.o'),sh('main.d')]
diag={}
for name,s,expect in checks:
 (case/'no.c').write_text(s)
 x=run(str(runner),'-c','no.c','-o','main.o','-MMD','-MF','main.d',check=False)
 assert x.returncode and expect in x.stderr,(name,x)
 assert canonical==[sh('main.o'),sh('main.d')],name
 diag[name]=x.stderr.strip()
# Existing input inode may not be clobbered as a dependency/output.
x=run(str(runner),'-c','main.c','-o','other.o','-MMD','-MF','local/defs.h',check=False)
assert x.returncode and 'aliases a compile prerequisite' in x.stderr,x
# Preserve previous plain -c capacity and no-tool-subprocess guarantees.
raw=b'unsigned plain(void){return 4u;}'
(case/'limit.c').write_bytes(raw+b' '*(128*1024-len(raw)))
cmd_limit=[str(runner),'-c','limit.c','-o','limit.o','-MMD']
no_path=dict(os.environ,PATH='')
def limit_call():
 return subprocess.run(cmd_limit,cwd=case,env=no_path,encoding='utf8',capture_output=True)
assert limit_call().returncode==0
saved=[sh('limit.o'),sh('limit.d')]
with (case/'limit.c').open('ab') as f:f.write(b' ')
assert limit_call().returncode!=0 and saved==[sh('limit.o'),sh('limit.d')]
r['plain128KiBAndRejectPlusOne']=True
observed(str(runner),'-c','undef.c','-MMD')
assert (case/'undef.d').read_bytes()==b'undef.o: undef.c local/undef.h\n'
shutil.copy(case/'undef.o',out/'undef.o')
observed(str(runner),'-c','guards.c','-MMD')
assert (case/'guards.d').read_bytes()==b'guards.o: guards.c local/guard.h\n'
shutil.copy(case/'guards.o',out/'guards.o')
observed(str(runner),'-c','otherwise.c','-MMD')
assert (case/'otherwise.d').read_bytes()==b'otherwise.o: otherwise.c local/otherwise.h\n'
shutil.copy(case/'otherwise.o',out/'otherwise.o')
observed(str(runner),'-c','conditions.c','-MMD')
assert (case/'conditions.d').read_bytes()==b'conditions.o: conditions.c local/mode.h\n'
shutil.copy(case/'conditions.o',out/'conditions.o')
observed(str(runner),'-c','macros.c','-MMD')
assert (case/'macros.d').read_bytes()==b'macros.o: macros.c local/range.h\n'
shutil.copy(case/'macros.o',out/'macros.o')
observed(str(runner),'-c','variadic.c','-MMD')
assert (case/'variadic.d').read_text()=='variadic.o: variadic.c local/variadic.h\n'
shutil.copy(case/'variadic.o',out/'variadic.o')
for stem in ('paste','paste_chain','additive','multiplicative','bitwise','comments','continued',
             'selection','character','wide_character','macro_continued','alias','function_alias','function_name_alias',
             'callable_alias','grouped','signed_group','minimum_group','iso646','fcntl_bits','scalar_types','cast_words','character_words','enum_words','lp64_transport'):
 observed(str(runner),'-c',stem+'.c','-MMD')
 assert (case/(stem+'.d')).read_text()==f'{stem}.o: {stem}.c local/{stem}.h\n'
 shutil.copy(case/(stem+'.o'),out/(stem+'.o'))
(out/'stringify.i').write_text(observed(str(runner),'-E','-P','stringify.c'))
(out/'continued.i').write_text(observed(str(runner),'-E','-P','continued.c'))
for stem in ('alias','alias_raw','function_alias','function_name_alias','callable_alias','grouped','signed_group','minimum_group','iso646','fcntl_bits','scalar_types','cast_words','character_words','enum_words'):
 (out/(stem+'.i')).write_text(observed(str(runner),'-E','-P',stem+'.c'))
# These lists are the acceptance contract, independent of the compiler's
# bucket layout. Exercise the original types in keywords.c and long in
# lp64_transport.c, without changing any original fixture's object.
admitted='int unsigned void return if else while for const break continue extern typedef struct enum long'.split()
type_specifiers=['signed','short','char','_Bool','union','float','double']
operator_keywords=['sizeof','_Alignof','_Static_assert','_Alignas','_Generic']
storage_specifiers=['inline','static','auto','register','_Thread_local','_Noreturn']
flow_keywords=['do','switch','case','default','goto']
type_qualifiers=['restrict','volatile']
reserved=('_Atomic _Complex _Imaginary').split()
keywords=set(admitted+reserved+type_specifiers+storage_specifiers+operator_keywords+type_qualifiers+flow_keywords)
neighbors=set()
for w in keywords:
 if w.startswith('_'):
  # Use ordinary user identifiers, not implementation-reserved names.
  neighbors.update(('x'+w, 'x'+w[1:]))
 else:
  neighbors.update((w[:-1], w+'7', w[0].upper()+w[1:]))
neighbors=sorted(neighbors-keywords)
names='keyword-identifiers.c'
(case/names).write_text(''.join(f'int {w}={i};\n' for i,w in enumerate(neighbors)))
shutil.copy(case/names,out/names)
for stem in ('keywords','keyword-identifiers'):
 observed(str(runner),'-c',stem+'.c','-MMD')
 assert (case/(stem+'.d')).read_text()==f'{stem}.o: {stem}.c\n'
 shutil.copy(case/(stem+'.o'),out/(stem+'.o'))
run(os.getenv('CC','cc'),'keywords.o','-o','keyword-flow')
run('./keyword-flow')
keyword_outputs=[sh('keywords.o'),sh('keywords.d')]
(case/'bad-keyword.c').write_text('#include "bad-keyword.h"\n')
keyword_diagnostics={}
for w in reserved+type_specifiers+storage_specifiers+operator_keywords+type_qualifiers+flow_keywords:
 (case/'bad-keyword.h').write_bytes(f'// preceding\r\ntypedef int Alias;\r\n  Alias {w}=1;\r\n'.encode())
 x=run(str(runner),'-c','bad-keyword.c','-MMD','-o','keywords.o',check=False)
 reason='C keyword outside the implemented grammar' if w in reserved else 'expected declaration name'
 column=9+len(w) if w in type_qualifiers+storage_specifiers or w=='_Alignas' else 9
 if w=='_Alignas': reason='expected ( after _Alignas'
 if w in ('auto','register'): column,reason=3,'invalid file-scope storage class'
 keyword_diagnostics[w]={'column':column,'reason':reason}
 assert x.returncode==1 and x.stderr==f'bad-keyword.h:3:{column}: error: {reason}\n',(w,x)
 assert keyword_outputs==[sh('keywords.o'),sh('keywords.d')],w
r['keywords']={'admitted':len(admitted)+len(type_specifiers)+len(operator_keywords)+len(type_qualifiers)+len(flow_keywords),
               'reserved':reserved,'typeSpecifiers':type_specifiers,'storageSpecifiers':storage_specifiers,
               'operatorKeywords':operator_keywords,'typeQualifiers':type_qualifiers,
               'flowKeywords':flow_keywords,'diagnostics':keyword_diagnostics,'identifiers':len(neighbors)}
observed(str(runner),'-c','token_words.c','-MMD')
assert (case/'token_words.d').read_text()=='token_words.o: token_words.c\n'
shutil.copy(case/'token_words.o',out/'token_words.o')
run(os.getenv('CC','cc'),'token_words.o','-o','token-words')
subprocess.run([case/'token-words'],cwd=case,check=True,timeout=4)
# Six opening tokens and four closing/return tokens. Keep the first
# token's byte offset above 16 bits and exercise the last usable slot.
token_head=' '*70000+'int token_limit(void) {\r\n'
token_tail='\r\n    return 0x2au;\r\n}\r\n'
limit_root='token-limit.c'
limit_header='token-limit.h'
(case/limit_root).write_text(f'#include "{limit_header}"\n')
(case/limit_header).write_bytes((token_head+';'*47989+token_tail).encode())
observed(str(runner),'-c',limit_root,'-MMD')
assert (case/'token-limit.d').read_text()==f'token-limit.o: {limit_root} {limit_header}\n'
shutil.copy(case/'token-limit.o',out/'token-limit.o')
for name in (limit_root,limit_header):
 shutil.copy(case/name,out/name)
token_outputs=[sh('token-limit.o'),sh('token-limit.d')]
(case/limit_header).write_bytes((token_head+';'*47990+token_tail).encode())
x=run(str(runner),'-c',limit_root,'-MMD',check=False)
assert x.returncode==1 and x.stderr==f'{limit_header}:4:1: error: token capacity exceeded\n',x
assert token_outputs==[sh('token-limit.o'),sh('token-limit.d')]
r['tokenRecord']={'limit':47999,'capacityReject':x.stderr.strip()}
# Each driver calls every function of its unit and checks the results.
drivers=src.parent/'drivers'
for stem,driver in (('cast_words','cast'),('character_words','character-words'),('enum_words','enum-words'),
                    ('lp64_transport','lp64')):
 run(os.getenv('CC','cc'),str(drivers/f'{driver}-driver.c'),stem+'.o','-o','words')
 run('./words')
r['diagnostics']=diag;r['retainedOutputs']=True
r['objects']={'before':first,'after':sh('main.o')}
(out/'native.json').write_text(json.dumps(r,indent=2)+'\n')
print(json.dumps(r, indent=2))
