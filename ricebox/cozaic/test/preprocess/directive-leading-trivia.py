#!/usr/bin/env python3
"""Replay leading directive trivia and its publication guards."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess

p=argparse.ArgumentParser(description=__doc__)
for option in ('compiler','baseline','reference-root','results'):
    p.add_argument('--'+option,type=Path,required=True)
a=p.parse_args()
cc,old,root,out=(getattr(a,k).resolve() for k in ('compiler','baseline','reference_root','results'))
out.mkdir()
env={k:v for k,v in os.environ.items() if k not in ('CPATH','C_INCLUDE_PATH','DEPENDENCIES_OUTPUT',
     'MAKEFLAGS','MAKEFILES','MFLAGS','GNUMAKEFLAGS','MAKEOVERRIDES')}
env.update(LC_ALL='C',SOURCE_DATE_EPOCH='1700000000')
strict={**env,'PATH':''}
gcc=root/'usr/bin/gcc'
triplet='x86_64-alpine-linux-musl'
ref=[gcc,'--sysroot='+str(root),'-B'+str(root/'usr/libexec/gcc'/triplet/'16.2.0')+'/',
     '-B'+str(root/'usr/bin')+'/', '-std=c17','-pedantic-errors']
def run(args,d,status=0,e=env):
    r=subprocess.run(list(map(str,args)),cwd=d,env=e,capture_output=True,timeout=30)
    assert r.returncode==status,(d,args,r.returncode,r.stdout,r.stderr)
    return r

def tokens(text):
    # These witnesses emit identifiers, integers and punctuators only.
    text=re.sub(rb'/\*.*?\*/',b' ',text,flags=re.S)
    assert b'"' not in text and b"'" not in text
    return re.findall(rb'[A-Za-z_][A-Za-z_0-9]*|[0-9]+|[^\s]',text)
def sha(data):return sha256(data).hexdigest()
def stamp(f):
    s=f.stat()
    return (f.read_bytes(),s.st_ino,s.st_size,s.st_mtime_ns,s.st_ctime_ns)
def pp(c,d,status=0):return run([c,'-E','-P','unit.c'],d,status,strict)
def obj(c,d,status=0):return run([c,'-MMD','-c','unit.c'],d,status,strict)
def pair(d,unit,hdr,end):
    d.mkdir(parents=True,exist_ok=True)
    inc=d/'include'
    inc.mkdir(exist_ok=True)
    (inc/'ftp.h').write_bytes(hdr.replace(b'\n',end))
    (d/'unit.c').write_bytes(unit.replace(b'\n',end))
    return d
def same_artifacts(d):return [(d/f).read_bytes() for f in ('unit.o','unit.d')]
assert run([gcc,'-dumpfullversion'],out).stdout.strip()==b'16.2.0'
assert run([gcc,'-dumpmachine'],out).stdout.strip()==triplet.encode()
header=(root/'usr/include/arpa/ftp.h').read_bytes()
assert sha(header)=='6424bd423562f20ff9c9fc4fe36b2e5aacf971149d73dbcf6ae3cb5bd51aa770'
needle=b'#define PRELIM 1\n'
inc=b'#include "include/ftp.h"\n'
body=b'int ftp_response(void){return PRELIM*100+COMPLETE*10+CONTINUE;}\n'
plain=inc+body
branch=inc+b"""#if 0
#if 1
#error still skipped
#endif
#elif PRELIM == 1
#undef PRELIM
#define PRELIM 1
"""+body+b"""#else
int ftp_response(void){return -1;}
#endif
"""
prefix=b'\t/**/ /* #undef PRELIM */ '
post=b'/**/ /* #define PRELIM 999 */ \t'
driver=out/'driver.c'
driver.write_bytes(b'int ftp_response(void);\nint main(void){return ftp_response()!=123;}\n')
run([*ref,'-O2','-c',driver,'-o',out/'driver.o'],out)
positives,controls,phase_cases,refusals,old_post_rejections=[],[],[],[],[]
for label,end in (('lf',b'\n'),('crlf',b'\r\n')):
    work=out/label
    for name,unit,u_variant,h_variant in (
       ('header-one',plain,plain,header.replace(needle,b' /* lead */ '+needle)),
       ('header-two',plain,plain,header.replace(needle,prefix+needle)),
       ('root-include',plain,prefix+inc+body,header),
       ('active-and-skipped-groups',branch,re.sub(rb'^#(?!error)',prefix+b'#',branch,flags=re.M),header),
       ('post-header',plain,plain,header.replace(needle,b'#'+post+needle[1:])),
       ('post-root-include',plain,b'#'+post+inc[1:]+body,header),
       ('post-both-sides',plain,prefix+b'#'+post+inc[1:]+body,header),
       ('post-groups',branch,re.sub(rb'^#(?!error)',b'#'+post,branch,flags=re.M),header),
    ):
        clean=pair(work/(name+'-control'),unit,header,end)
        test=pair(work/name,u_variant,h_variant,end)
        baseline=pp(old,clean).stdout
        obj(old,clean)
        if name.startswith('post-'):
            before=pp(old,test,1)
            rejected=obj(old,test,1)
            assert not before.stdout and (before.stdout,before.stderr)==(rejected.stdout,rejected.stderr)
            assert b': error: unsupported preprocessing directive' in before.stderr
            assert not (test/'unit.o').exists() and not (test/'unit.d').exists()
            old_post_rejections.append({'name':label+'-'+name,'diagnostic':before.stderr.decode().strip()})
        assert pp(cc,test).stdout==baseline
        obj(cc,test)
        assert same_artifacts(test)==same_artifacts(clean)
        deps=b'unit.o: unit.c include/ftp.h\n'
        assert (test/'unit.d').read_bytes()==deps
        g=run([*ref,'-E','-P','unit.c'],test).stdout
        assert tokens(g)==tokens(baseline) and b'return 1*100+2*10+3;' in g
        run([*ref,'-O2','-MMD','-MF','ref.d','-MT','unit.o','-c','unit.c','-o','ref.o'],test)
        assert (test/'ref.d').read_bytes()==deps
        for o in ('unit.o','ref.o'):
            run([*ref,'-static','-no-pie','-Wl,-z,text',o,out/'driver.o','-o','linked'],test)
            assert run([test/'linked'],test).stdout==b''
        positives.append({'name':label+'-'+name,'typed_result':123,'object':sha((test/'unit.o').read_bytes())})
    for name,extra in (
       ('comment-only',b'/* #undef PRELIM */\n'),
       ('open-comment',b'/* open\n #undef PRELIM\n*/\n'),
       ('ordinary-token',b'int before(void){return PRELIM;} /* #undef PRELIM */\n'),
       ('old-condition-splice',b'#if 1 && '+bytes([92,10])+b' PRELIM\n#define EXTRA 0\n#endif\n'),
       ('old-formal-splice',b'#define COPY(va'+bytes([92,10])+b'lue) (value)\n'
                             b'int before(void){return COPY(PRELIM);}\n'),
    ):
        d=pair(work/name,inc+extra+body,header,end)
        before=pp(old,d).stdout
        obj(old,d)
        keep=same_artifacts(d)
        assert pp(cc,d).stdout==before
        obj(cc,d)
        assert same_artifacts(d)==keep
        controls.append(label+'-'+name)
    d=pair(work/'holds',plain,header,end)
    obj(old,d)
    paths=[d/f for f in ('unit.o','unit.d')]
    owned=[stamp(f) for f in paths]
    for name,data in (
        ('after-open-comment',b'/* open\n*/ #define INERT 1\n'+plain),
        ('leading-splice',prefix+b'#if 1 && '+bytes([92,10])+b' 1\n'+plain+b'#endif\n'),
        ('post-line-comment',b'# // nothing follows\n'+plain),
        ('post-empty',b'# /**/ \n'+plain),
        ('post-splice',b'#'+post+b'if 1 && '+bytes([92,10])+b' 1\n'+plain+b'#endif\n'),
    ):
        ok=pair(work/name,data,header,end)
        assert tokens(pp(cc,ok).stdout)==tokens(run([*ref,'-E','-P','unit.c'],ok).stdout)
        obj(cc,ok)
        assert same_artifacts(ok)==[entry[0] for entry in owned]
        phase_cases.append(label+'-'+name)
    for name,data in (
        ('midline-sharp',inc+b'int before(void){return PRELIM;} /* comment */ #undef PRELIM\n'+body),
        ('missing-close',plain+b'/* unfinished\n'),
        ('post-unclosed',b'# /* open comment\n'+plain),
        ('post-no-join',b'#d/**/efine UNUSED 1\n'+plain),
    ):
        (d/'unit.c').write_bytes(data.replace(b'\n',end))
        expect_pp=0 if name=='midline-sharp' else 1
        before=pp(old,d,expect_pp);after=pp(cc,d,expect_pp)
        if name.endswith(('close','unclosed')):
            at=data.rindex(b'/*')
            line,col=data[:at].count(b'\n')+1,at-data.rfind(b'\n',0,at)
            assert after.stderr==f'unit.c:{line}:{col}: error: unterminated block comment in source file\n'.encode()
        else:
            assert (before.stdout,before.stderr)==(after.stdout,after.stderr)
        if name=='midline-sharp':
            assert b'#undef 1' in after.stdout and b'return 1*100+2*10+3;' in after.stdout
        before=obj(old,d,1);after=obj(cc,d,1)
        assert not after.stdout and [stamp(f) for f in paths]==owned
        if not name.endswith(('close','unclosed')):
            assert before.stderr==after.stderr
        refusals.append({'name':label+'-'+name,'diagnostic':after.stderr.decode().strip()})
    malformed=b'#if 1 + )\n#endif\n'
    (d/'unit.c').write_bytes(malformed.replace(b'\n',end))
    before=obj(old,d,1)
    match=re.fullmatch(rb'unit.c:1:(\d+): error: (.*)\n',before.stderr)
    assert match
    for name,bad,bias in (
        ('mapped-new-path',prefix+malformed,len(prefix)),
        ('mapped-marker-path',b'#'+post+malformed[1:],len(post)),
    ):
        (d/'unit.c').write_bytes(bad.replace(b'\n',end))
        after=obj(cc,d,1)
        assert after.stderr==f'unit.c:1:{int(match[1])+bias}: error: '.encode()+match[2]+b'\n'
        assert not after.stdout and [stamp(f) for f in paths]==owned
        refusals.append({'name':label+'-'+name,'diagnostic':after.stderr.decode().strip()})
    (d/'unit.c').write_bytes(plain.replace(b'\n',end))
    obj(cc,d)
    assert same_artifacts(d)==[x[0] for x in owned]

report=dict(positives=positives,old_byte_exact=controls,refusals=refusals,old_post_rejections=old_post_rejections,
            phase_cases=phase_cases,
            prior_artifacts_held=True,restored=True,gcc_mixed_links=len(positives),gcc_reference_links=len(positives),
            header_sha=sha(header),scope='directive tokens with phase-2 and phase-3 trivia')
(out/'manifest.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report))
