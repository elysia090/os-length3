#!/usr/bin/env python3
"""Bounded read-only byte indexing, real extracted skip_class and ELF evidence."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent/'abi'))
from elfcheck import read_et_rel, section_bytes
from words import decode_text, includes

parser = argparse.ArgumentParser(description=__doc__)
for key in ('compiler', 'baseline', 'reference-root', 'results'):
    parser.add_argument('--'+key, required=True, type=Path)
a = parser.parse_args()
cli, old, root, out = (p.resolve() for p in (a.compiler, a.baseline, a.reference_root, a.results))
out.mkdir(parents=True, exist_ok=True)
env = {**os.environ, 'LC_ALL': 'C', 'SOURCE_DATE_EPOCH': '1700000000'}
for key in ('CPATH', 'C_INCLUDE_PATH', 'DEPENDENCIES_OUTPUT', 'MAKEFLAGS', 'MAKEFILES',
            'MFLAGS', 'GNUMAKEFLAGS', 'MAKEOVERRIDES'):
    env.pop(key, None)
strict = {**env, 'PATH': ''}
linker = env.get('CC_LINKER', 'cc')
opts = ['-MMD', '-c', 'unit.c']
sha = lambda b: hashlib.sha256(b).hexdigest()
read = lambda d, k: (d/k).read_bytes()


def run(cmd, cwd=out, *, settings=env, status=0):
    r = subprocess.run([str(x) for x in cmd], cwd=cwd, env=settings,
                       capture_output=True, timeout=30)
    assert r.returncode == status, (cmd, r.returncode, r.stdout, r.stderr)
    return r


def write(d, files):
    d.mkdir(parents=True, exist_ok=True)
    for key, blob in files.items():
        (d/key).write_bytes(blob)


gcc, make = (root/'usr/bin'/k for k in ('gcc','make'))
target = run([gcc, '-dumpmachine']).stdout.decode().strip()
version = run([gcc, '-dumpfullversion']).stdout.decode().strip()
assert (version, target) == ('16.2.0', 'x86_64-alpine-linux-musl')
assert run([make,'--version']).stdout.startswith(b'GNU Make 4.4.1\n')
ref = [gcc, f'-B{root}/usr/libexec/gcc/{target}/{version}/', f'-B{root}/usr/bin/',
       '-std=c11', '-pedantic-errors', '-Wall', '-Wextra', '-Werror']
rows, links, blobs = [], [], {}

ricebox = here.parents[2]
word = (ricebox/'toolchain/word.h').read_bytes().splitlines(keepends=True)
literal = (ricebox/'you/src/re/literal.h').read_bytes()
entry = b'u32 skip_entry(const u8 *p, u32 n, u32 i) { return skip_class(p,n,i); }\n'
start = literal.index(b'static u32 skip_class(')
end = literal.index(b'\n}\n', start)+3
typedefs = word[11]+word[13]
assert typedefs == b'typedef unsigned int u32;\ntypedef unsigned char u8;\n'
stock = typedefs + literal[start:end] + entry
assert len(stock) == 564 and sha(stock) == 'e81a02f7af06b9ed34a13fcf0a8b3f3ca1bc6b38fc9357c6c6c9fda6d31c5c1c'
quote = b'#include "subject.h"\r\n'
crlf = lambda b: b.replace(b'\n', b'\r\n')
edited = stock.replace(b"p[i] == '^'", b"p[i] == '!'")
assert len(edited) == len(stock) and edited != stock
bad = stock.replace(b'p[i]', b'p[1]', 1)
history = out/'predecessor'
write(history, {'unit.c':stock})
before = run([old, *opts], history, settings=strict, status=1)
assert not before.stdout and before.stderr == b'unit.c:5:17: error: expected an integer value\n'
assert not (history/'unit.o').exists() and not (history/'unit.d').exists()
(history/'old.err').write_bytes(before.stderr)
(history/'unit.i').write_bytes(run([old, '-E', '-P', 'unit.c'], history, settings=strict).stdout)


def admit(name, files, *, modes=(), locate=False, old_equal=False):
    d = out/name
    write(d, files)
    cpp = run([cli, '-E', '-P', 'unit.c'], d, settings=strict).stdout
    assert cpp == run([old, '-E', '-P', 'unit.c'], d, settings=strict).stdout
    (d/'unit.i').write_bytes(cpp)
    run([cli, *opts], d, settings=strict)
    dep = ('unit.o: '+' '.join(files)+'\n').encode()
    assert read(d, 'unit.d') == dep
    if modes:
        # These sources contain no whitespace-bearing literals; splitting
        # ignores only the printers' newline/whitespace choices.
        assert cpp.split() == run([*ref, '-E', '-P', 'unit.c'], d).stdout.split()
    for opt in modes:
        run([*ref, f'-O{opt}', *opts, '-MT', 'unit.o', '-MF', 'ref.d',
             '-o', f'gcc{opt}.o'], d)
        assert read(d, 'ref.d') == dep
    row = dict(name=name, inputs=list(files), pp='unit.i', object='unit.o')
    if locate:
        row.update(locate=[cpp.index(b'p[i]')], locations=[dict(file='subject.h', line=5, column=16)])
    rows.append(row)
    blobs[name] = read(d, 'unit.o')
    if old_equal:
        run([old, *opts, '-o', 'old.o', '-MT', 'unit.o'], d, settings=strict)
        assert read(d, 'old.o') == blobs[name] and read(d, 'old.d') == dep
    return d


original = admit('original', {'unit.c':stock}, modes=(0,2))
assert read(original, 'unit.i') == read(history, 'unit.i') == stock
admit('raw-name', {'unit.c':stock.replace(b'const u8',b'const unsigned char')}, modes=(2,))
admit('header', {'unit.c':quote,'subject.h':crlf(stock)}, modes=(2,), locate=True)
admit('edited', {'unit.c':quote,'subject.h':crlf(edited)}, modes=(0,2), locate=True)
assert blobs['original'] == blobs['raw-name'] == blobs['header'] != blobs['edited']

probes = typedefs + b'''
u32 choose_index(u32);
int byte_value(const u8 *p,u32 i){return p[i];}
int byte_effect(const u8 *p,u32 i){return p[choose_index(i)];}
int byte_lazy(const u8 *p,u32 i,int take){return take&&p[choose_index(i)]!=0;}
unsigned byte_unsigned(const u8 *p,u32 i){return (unsigned)p[i]+0xff000000u;}
long byte_wide(const u8 *p,u32 i){return p[i]+123L;}
int byte_promoted(const u8 *p,u32 i){return (p[i]-1)<0;}
int byte_selected(const u8 *p,u32 i,u32 j,int pick){return p[(pick?i:j)];}
int byte_indirect(const u8 *p,u32 i){return p[(unsigned)p[i]];}
int byte_narrowed(const u8 *p,u32 i,unsigned long x){return p[(i=x)];}
int byte_shadow(const u8 *p,u32 i){
    int sum=0;
    {int p[2]; p[0]=5; p[1]=8; sum=p[i];}
    return sum+(p[i]);
}
'''
admit('values', {'unit.c':probes}, modes=(0,2))
admit('old-words', {'unit.c':b'''
int from_words(unsigned i) { int v[2]; v[0]=7; v[1]=9; return v[i]; }
int from_signed_words(int i) { int v[2]; v[0]=7; v[1]=9; return v[i]; }
void put_byte_ptr(const unsigned char *);
void forward_only(const unsigned char *p){put_byte_ptr(p);}
'''}, old_equal=True)
lost_high = probes.replace(b'return p[i];', b'return p[i]&127;', 1)
double_index = probes.replace(b'return p[choose_index(i)];',
                              b'choose_index(i);return p[choose_index(i)];', 1)
assert lost_high != probes and double_index != probes
admit('wrong-byte', {'unit.c':lost_high}, modes=(2,))
admit('wrong-effects', {'unit.c':double_index}, modes=(2,))


def audit(name):
    path = out/name/'unit.o'
    raw, sections, symbols, relocs = read_et_rel(path)
    text_sec = next(s for s in sections if s['name'] == '.text')
    text = section_bytes(raw, text_sec)
    ops = decode_text(path, text)
    funcs = {s['name']:s for s in symbols if s['type']==2 and s['section']==text_sec['index']}
    code = {key:[(at, text[at:at+size], op) for at,(size,op) in sorted(ops.items())
                 if includes(fn, at, size)] for key,fn in funcs.items()}
    # A memory operand at a decoded instruction boundary, not a byte substring.
    movzx = bytes.fromhex('0f b6 04 02')
    sites = [(key,at) for key,body in code.items() for at,b,op in body if b==movzx]
    assert all(ops[at]==(4,'movzx eax,BYTE PTR [rdx+rax*1]') for _,at in sites)
    for key,at in sites:
        j = next(i for i,(p,_,_) in enumerate(code[key]) if p==at)
        assert code[key][j-1][1].startswith(bytes.fromhex('48 8b 95'))
        assert len(code[key][j-1][1])==7
    if name == 'original':
        assert not relocs and len(sites)==9 and {key for key,_ in sites}=={'skip_class'}
        assert (funcs['skip_class']['bind'],funcs['skip_entry']['bind']) == (0,1)
        calls = [(at,b) for body in code.values() for at,b,_ in body if b[:1]==b'\xe8']
        assert len(calls)==2 and {at+5+int.from_bytes(b[1:],'little',signed=True)
                                   for at,b in calls}=={funcs['skip_class']['value']}
        assert 'byte_at' not in {s['name'] for s in symbols}
    else:
        assert len(sites)==11
        for f in ('byte_effect','byte_lazy'):
            body = code[f]
            j, = [i for i,(_,b,_) in enumerate(body) if b==movzx]
            assert body[j-3][1]==b'\xe8\0\0\0\0' and body[j-2][1]==b'\x89\xc0'
            off = body[j-3][0]+1
            _, info, add = next(row for row in relocs if row[0]==off)
            assert (symbols[info>>32]['name'],info&0xffffffff,add)==('choose_index',4,-4)
        assert len(relocs)==2 and all(b!=b'\x48\x63\xc0' for _,b,_ in code['byte_wide'])
        start = next(i for i,(_,b,_) in enumerate(code['byte_value']) if b==movzx)
        assert [b.hex() for _,b,_ in code['byte_value'][start-2:start+1]]==[
            '8b85f4ffffff','488b95f8ffffff','0fb60402']
    return dict(bytes=len(raw), text=len(text), sha=sha(raw), sites=len(sites), relocations=len(relocs))


original_shape = audit('original')
value_shape = audit('values')
driver = here/'byte-index-driver.c'
run([*ref,'-O2','-c',driver,'-o','driver.o'])
expected = b'79 bounded skip cases through depth 64; edit, promotion and bytes 0/127/128/255; 8 executed and 4 skipped index effects OK\n'
(out/'expected.stdout').write_bytes(expected)

def link(name, sk, vals, *, argv=(), status=0):
    path = out/('app-'+name)
    args = [sk,vals]
    run([linker,'driver.o',*['/'.join(entry) for entry in args],'-o',path])
    actual = run([path,*argv],status=status)
    assert actual.stdout == (expected if not status else b'') and not actual.stderr
    if any(n=='unit.o' for _,n in args):
        links.append(dict(name=name,parts=args,args=argv,status=status))


for s,v in itertools.product(('unit.o','gcc0.o','gcc2.o'),repeat=2):
    link(f'original-{s}-{v}', ('original',s), ('values',v))
link('raw-name',('raw-name','unit.o'),('values','unit.o'))
link('edited',('edited','unit.o'),('values','unit.o'),argv=('edited',))
link('wrong-edit',('edited','unit.o'),('values','unit.o'),status=5)
for name in ('wrong-byte','wrong-effects'):
    link(name,('original','unit.o'),(name,'unit.o'),status=5)
    link(name+'-gcc',('original','gcc2.o'),(name,'gcc2.o'),status=5)

# All actual calls above have valid array extent. Never execute rejected C.
errpat = re.compile(r'([^:]+):(\d+):(\d+): error: (.+)\n')
def reject(name, source, location, reason, *, include=False, old_same=False):
    file = 'subject.h' if include else 'unit.c'
    files = {'unit.c':quote,'subject.h':crlf(source)} if include else {'unit.c':source}
    d = out/name
    write(d, files)
    old_d = read(original, 'unit.d')
    write(d, {'unit.o':blobs['original'],'unit.d':old_d})
    new = run([cli,*opts],d,settings=strict,status=1)
    m = errpat.fullmatch(new.stderr.decode())
    assert not new.stdout and m and m.groups()==(file,*map(str,location),reason), (name,new.stderr)
    assert read(d,'unit.o')==blobs['original'] and read(d,'unit.d')==old_d
    if old_same:
        assert run([old,*opts],d,settings=strict,status=1).stderr == new.stderr
        assert read(d,'unit.o')==blobs['original'] and read(d,'unit.d')==old_d
    (d/'diagnostic.txt').write_bytes(new.stderr)
    rows.append(dict(name=name,inputs=list(files),phase='object',
                     error=dict(file=file,line=location[0],column=location[1],reason=reason)))


def body(expr):
    return f'int f(const unsigned char *p,unsigned i){{return {expr};}}\n'.encode()


want_uint = 'byte read requires an unsigned int index'
unsupported = 'unsupported or missing expression'
need_int = 'expected an integer value'
no_semi = 'expected ; after return'
keyword = 'C keyword outside the implemented grammar'
not_write = 'assignment needs a writable lvalue'
not_change = 'increment needs a writable scalar lvalue'
for name,src,col,reason in (
    ('signed', b'int f(const unsigned char *p,int i){return p[i];}\n',47,want_uint),
    ('long', b'int f(const unsigned char *p,unsigned long i){return p[i];}\n',57,want_uint),
    ('pair', b'struct P{int a;int b;};int f(const unsigned char *p,struct P i){return p[i];}\n',75,want_uint),
    ('void', b'void g(void); int f(const unsigned char *p){return p[g()];}\n',57,want_uint),
    ('pointer',body('p[p]'),52,want_uint), ('signed-literal',body('p[1]'),52,want_uint),
    ('missing-index',body('p[]'),51,unsupported), ('missing-bracket',body('p[i'),52,'expected ]'),
    ('extra-index',body('p[i][i]'),53,no_semi), ('member',body('p[i].i'),54,'member access requires a pair'),
    ('unknown',body('p[nothing]'),51,'unknown variable'),
    ('value-depth',body('p['+'('*100+'i'+')'*100+']'),98,'expression nesting too deep'),
    ('assignment',b'void f(const unsigned char *p,unsigned i){p[i]=0;}\n',49,not_write),
    ('compound',b'void f(const unsigned char *p,unsigned i){p[i]+=1;}\n',50,not_write),
    ('prefix',body('++p[i]'),55,not_change), ('postfix',body('p[i]++'),53,not_change),
    ('not-pointer',b'void g(const unsigned char *);void f(const unsigned char *p,unsigned i){g(p[i]);}\n',
     79,'expected matching const unsigned char * argument'),
):
    reject(name,src,(1,col),reason)
reject('header-invalid',bad,(5,19),want_uint,include=True)
for name,src,at,reason in (
    ('address',body('&p[i]'),(1,49),unsupported), ('dereference',body('*p'),(1,49),unsupported),
    ('plain-char',b'int f(const char *p,unsigned i){return p[i];}\n',(1,41),need_int),
    ('wide-base',b'int f(unsigned long p,unsigned i){return p[i];}\n',(1,43),no_semi),
    ('commuted',body('i[p]'),(1,50),no_semi), ('grouped-base',body('(p)[i]'),(1,52),need_int),
    ('pointer-add',body('(p+i)[0u]'),(1,53),need_int),
    ('sizeof',body('sizeof(p[i])'),(1,49),keyword),
    ('generic',body('_Generic(p[i], int:0)'),(1,49),keyword),
    ('volatile',b'int f(const volatile unsigned char *p,unsigned i){return p[i];}\n',(1,13),keyword),
    ('narrow-return',b'unsigned char f(const unsigned char *p,unsigned i){return p[i];}\n',(1,1),
     'narrow integer types are supported only in scalar typedef declarations'),
    ('lex-first',body('p[1]')+b'_Atomic int x;\n',(2,1),keyword),
    ('pp-first',body('p[1]')+b'#error sentinel\n',(2,2),'unsupported preprocessing directive'),
    ('array-bare',b'int f(void){int p[2]; return p;}\n',(1,31),'arrays only support scalar subscripting'),
    ('array-index-type',b'int f(unsigned long i){int p[2];return p[i];}\n',(1,43),'64-bit integer operation outside scalar transport'),
    ('alias-rebound',b'typedef signed char u8;int f(const u8 *p,unsigned i){return p[i];}\n',
     (1,30),'const-qualified automatic/parameter types outside subset'),
    ('alias-absent',b'int f(const u8 *p,unsigned i){return p[i];}\n',
     (1,7),'const-qualified automatic/parameter types outside subset'),
):
    reject(name,src,at,reason,old_same=True)

with tempfile.TemporaryDirectory(prefix='cozaic-byte-index-make-') as tmp:
    d = Path(tmp)
    write(d, {'unit.c':quote,'subject.h':crlf(stock),'values.c':probes,'driver.o':read(out,'driver.o')})
    (d/'Makefile').write_text('''app: unit.o values.o driver.o
	$(LINKER) -o $@ $^
%.o: %.c
	$(COZAIC) -MMD -c $<
-include unit.d values.d
''')
    for f in d.iterdir():
        os.utime(f,(1700000000,1700000000))
    cmd = [make,'-rR','--no-print-directory','app',f'COZAIC={cli}',f'LINKER={linker}']
    run(cmd,d)
    assert run(['./app'],d).stdout==expected and read(d,'unit.o')==blobs['header']
    for epoch,is_edit in ((1700000001,True),(1700000003,False)):
        products = ('app','unit.o','values.o','driver.o')
        for n in products:
            os.utime(d/n,(epoch,epoch))
        run([*cmd,'-q'],d)
        (d/'subject.h').write_bytes(crlf(edited if is_edit else stock))
        os.utime(d/'subject.h',(epoch+1,epoch+1))
        run([*cmd,'-q'],d,status=1)
        run(cmd,d)
        run([*cmd,'-q'],d)
        assert run(['./app',*(['edited'] if is_edit else [])],d).stdout==expected
        assert {n for n in products if (d/n).stat().st_mtime_ns!=epoch*10**9}=={'app','unit.o'}
        assert read(d,'unit.o')==blobs['edited' if is_edit else 'header']
        assert read(d,'unit.d')==b'unit.o: unit.c subject.h\n'

record = dict(fixtures=len(rows),rejects=sum('error' in x for x in rows),
              exactOldRejects=17,authenticBytes=len(stock),authenticSHA=sha(stock),
              original=original_shape,values=value_shape,boundedCases=79,insideDepth=64,
              executedIndexEffects=8,skippedIndexEffects=4,linkedWorkerCases=len(links),
              mixedLinkMatrix=9,pureGccLinks=4,validSourceControls=3,dependentOnlyMake=True)
for name,data in (('manifest',rows),('links',links),('native',record)):
    (out/(name+'.json')).write_text(json.dumps(data,indent=2)+'\n')
print(json.dumps(record))
