#!/usr/bin/env python3
"""Bounded disposable Linux CLI and GNU Make tests; no compiler system fallback."""
from pathlib import Path
import argparse, os, shutil, struct, subprocess, tempfile
D=Path(__file__).resolve().parent
SRC=D.parents[1]/"src"
CLI=SRC/"driver/native/cli.c"
PREPROCESS=tuple(SRC/"preprocess"/(name+".c") for name in ("preprocess","condition","macros"))
Parser=argparse.ArgumentParser();Parser.add_argument('--core',type=Path,help='optional real compiler core source or object');args=Parser.parse_args()
CC=os.getenv('CC','cc')
# Match build.sh: embedded headers exceed ISO C's minimum string capacity.
HOST_FLAGS=['-std=c11','-O2','-Wall','-Wextra','-Werror']
M=shutil.which('make');READELF=shutil.which('readelf')
assert M and READELF,'GNU make and readelf are required for these checks'
passed=[]
with tempfile.TemporaryDirectory(prefix='cozaic-cli-test-') as path:
 p=Path(path);w=p/'work';w.mkdir(); build=lambda *spec:subprocess.run([CC,*HOST_FLAGS,*map(str,spec)],check=True,cwd=p)
 b=p/'cozaic';build(CLI,*PREPROCESS,D/'stub-core.c','-o',b)
 r=p/'cozaic-fault-rename';f=p/'cozaic-fault-sync'
 for exe,rename,sync in [(r,2,0),(f,0,2)]:
  build(f'-DFAIL_RENAME={rename}',f'-DFAIL_SYNC={sync}',CLI,*PREPROCESS,D/'stub-core.c',D/'faults.c','-Wl,--wrap=renameat2','-Wl,--wrap=fsync','-o',exe)
 def run(*argv,exe=b,cwd=w):return subprocess.run([exe,*map(str,argv)],cwd=cwd,timeout=4,capture_output=True,env={**os.environ,'LC_ALL':'C'})
 def assertstatus(ret,code,part=None):
  assert ret.returncode==code,(ret.args,ret.returncode,ret.stderr)
  assert ret.stdout==b'',(ret.args,ret.stdout)
  if part is not None:assert part in ret.stderr,(ret.args,part,ret.stderr)
 def checkelf(path):
  ret=subprocess.run([READELF,'-h',path],check=True,capture_output=True,env={**os.environ,'LC_ALL':'C'}).stdout
  assert b'REL (Relocatable file)' in ret and b'Advanced Micro Devices X86-64' in ret,ret
 def no_scratch():assert not list(w.rglob('.cozaic-*.tmp')),list(w.rglob('.cozaic-*.tmp'))
 (w/'src').mkdir();(w/'src'/'input.c').write_text('stub accepts this\n');(w/'other.c').write_text('other\n')
 for argv in [(),('input.c',),('-c',),('-S','-c','src/input.c'),('-E','-c','src/input.c'),('-c','src/input.c','other.c'),('-c','-c','src/input.c'),('-c','src/input.c','-o'),('-c','src/input.c','-o','-'),('-c','src/input.c','-o','out','-o','2'),('-c','src/input.c','-MF','z.d'),('-c','src/input.c','-MMD','-MMD'),('-c','src/input.c','-MMD','-MF','z.d','-MF','z2.d'),('-c','src/input.C'),('-c','src/input.c','-obinary.o'),('-c','src/input.c','-MMD','-o','x%y.o'),('-c','src/input.c','-MMD','-o','x:y.o'),('-c','src/input.c','-MMD','-o','x$y.o'),('-c','src/input.c','-MMD','-o','.c.o'),('-c','src/input.c','-o','tab\tpath')]:
  assertstatus(run(*argv),2,b'usage:')
 passed.append('20 invalid flag/form/path cases fail as usage before publication');assert not (w/'input.o').exists();no_scratch()
 assertstatus(run('-c','src/input.c','-MMD'),0);checkelf(w/'input.o');assert len((w/'input.o').read_bytes())==128
 assert (w/'input.d').read_bytes()==b'input.o: src/input.c\n';assert not (w/'src'/'input.o').exists()
 for x in ('input.o','input.d'):assert (w/x).stat().st_mode & 0o077 == 0
 passed.append('default object in CWD and source-only prerequisite')
 d=w/'雪 space#hash';d.mkdir();(d/'seed #0.c').write_text('fresh\n')
 out='雪 space#hash/done #0.o'; dep='雪 space#hash/deps shown.d'; src='雪 space#hash/seed #0.c'
 assertstatus(run('-MF',dep,'-o',out,'-MMD',src,'-c'),0)
 expected=(r'雪\ space\#hash/done\ \#0.o: 雪\ space\#hash/seed\ \#0.c'+'\n').encode()
 assert (w/dep).read_bytes()==expected,(w/dep).read_bytes()
 mk=lambda *av:subprocess.run([M,'-rR','-f',dep,*av],cwd=w,timeout=4,capture_output=True,env={**os.environ,'LC_ALL':'C'})
 k=mk('-q',out);assert k.returncode==0,(k.returncode,k.stdout,k.stderr)
 (w/src).rename(d/'moved.c');k=mk('-q',out);assert k.returncode==2 and src.encode() in k.stderr,(k.returncode,k.stderr)
 passed.append('GNU Make reads escaped spaces/#, preserves UTF-8 path bytes, and requires the literal original source');no_scratch()
 s=w/'diag.c';s.write_bytes(b'ok\r\n\t FAIL\n');(w/'keep.o').write_bytes(b'OLD-OBJ');(w/'keep.d').write_bytes(b'OLD-DEP')
 want=['-c','diag.c','-o','keep.o','-MMD'];assertstatus(run(*want),1,b'diag.c:2:3: error: stub rejected token')
 assert (w/'keep.o').read_bytes()==b'OLD-OBJ' and (w/'keep.d').read_bytes()==b'OLD-DEP';no_scratch()
 passed.append('CRLF byte-column diagnostic; compile failure preserves both previous artifacts')
 s.write_text('EOFDIAG\n');assertstatus(run(*want),1,b'diag.c:2:1: error: unterminated form');no_scratch()
 for invalid in ('LIE','LARGE'):
  s.write_text(invalid+'\n');assertstatus(run(*want),1,b'x86-64 ELF relocatable');assert (w/'keep.o').read_bytes()==b'OLD-OBJ';no_scratch()
 s.write_text('PASS\n');assertstatus(run(*want,'-MF','missing/keep.d'),1,b'open output directory');assert (w/'keep.o').read_bytes()==b'OLD-OBJ';no_scratch()
 os.symlink('diag.c',w/'link.c');assertstatus(run('-c','link.c'),1,b'open local source');
 os.mkfifo(w/'fifo.c');assertstatus(run('-c','fifo.c'),1,b'not a regular file');
 os.symlink('diag.c',w/'evil.o');assertstatus(run('-c','diag.c','-o','evil.o'),1,b'refusing to replace');assert (w/'evil.o').is_symlink()
 os.link(w/'diag.c',w/'input-alias.o');assertstatus(run('-c','diag.c','-o','input-alias.o'),1,b'aliases the input');assert s.read_bytes()==b'PASS\n'
 assertstatus(run(*want,'-MF','./keep.o'),1,b'must be separate files');assert (w/'keep.o').read_bytes()==b'OLD-OBJ'
 os.link(w/'keep.o',w/'hard-dep.d');assertstatus(run(*want,'-MF','hard-dep.d'),1,b'must be separate files');no_scratch()
 passed.append('bad ELF, missing output parent, source/output symlink, FIFO, and hard/path alias checks are fail-closed')
 (w/'length.c').write_bytes(b' '*(128*1024));assertstatus(run('-c','length.c'),0);(w/'length.c').write_bytes(b' '*(128*1024+1));
 assertstatus(run('-c','length.c'),1,b'exceeds input capacity');assert (w/'length.o').read_bytes()[:4]==b'\x7fELF';
 passed.append('exact 128 KiB accepted and +1 rejected without losing the output');no_scratch()
 for extra in [r,f]:
  inode=(w/'keep.d').stat().st_ino
  assertstatus(run(*want,exe=extra),1,b'Input/output error');assert (w/'keep.o').read_bytes()==b'OLD-OBJ';assert (w/'keep.d').read_bytes()==b'OLD-DEP';assert (w/'keep.d').stat().st_ino==inode;no_scratch()
 assertstatus(run('-c','diag.c','-o','new.o','-MMD',exe=r),1,b'Input/output error');assert not (w/'new.o').exists() and not (w/'new.d').exists();no_scratch()
 passed.append('injected second fsync/rename failures restore original object/sidecar, including originally absent pair')
 # Fatal failure of both the second publication and the rollback: prove the
 # previously existing dependency inode is kept in its recoverable staging name.
 x=p/'cozaic-fault-flush-and-restore';build('-DFAIL_RENAME=2','-DFAIL_SYNC=0','-DFAIL_ROLLBACK=3',CLI,*PREPROCESS,D/'stub-core.c',D/'faults.c','-Wl,--wrap=renameat2','-Wl,--wrap=fsync','-o',x)
 wd=w/'failed-rollback';wd.mkdir();(wd/'diag.c').write_bytes(b'PASS\n');(wd/'keep.o').write_bytes(b'OLD-OBJ');(wd/'keep.d').write_bytes(b'OLD-DEP');orig_inode=(wd/'keep.d').stat().st_ino
 assertstatus(run(*want,cwd=wd,exe=x),1,b'previous destination retained in staging file');kept=list(wd.glob('.cozaic-*.tmp'));assert len(kept)==1 and kept[0].stat().st_ino==orig_inode and kept[0].read_bytes()==b'OLD-DEP';assert (wd/'keep.o').read_bytes()==b'OLD-OBJ';
 # Only files made by this disposable test, not a user's artifact.
 kept[0].rename(wd/'retained-previous.d');no_scratch()
 passed.append('failure of rollback itself retains the old sidecar inode for explicit recovery')
 assertstatus(run(*want),0);checkelf(w/'keep.o');assert (w/'keep.d').read_bytes()==b'keep.o: diag.c\n';no_scratch()
 passed.append('successful transaction replaces both existing files')
 if args.core:
  real=p/'real-cozaic';build(CLI,*PREPROCESS,args.core.resolve(),'-o',real)
  unit=w/'unit.c';unit.write_text('int answer(int n) { if (n < 0) return 7; return n + 10; }\n'); assertstatus(run('-c','unit.c','-MMD',exe=real),0);checkelf(w/'unit.o')
  assert (w/'unit.d').read_bytes()==b'unit.o: unit.c\n';orig=(w/'unit.o').read_bytes();dep_orig=(w/'unit.d').read_bytes()
  host=w/'verify.c';host.write_text('int answer(int); int main(void){return answer(4)!=14 || answer(-2)!=7;}\n');build(host,w/'unit.o','-o',w/'verify');subprocess.run([w/'verify'],check=True,timeout=4)
  unit.write_text('#include <stdio.h>\nint answer(int n){return n;}\n');
  ret=run('-c','unit.c','-MMD',exe=real);assertstatus(ret,1,b'only quoted project-local includes are supported');assert (w/'unit.o').read_bytes()==orig and (w/'unit.d').read_bytes()==dep_orig;no_scratch()
  passed.append('real core: independent linked ELF runtime check + explicit dependency + unsupported angle include preserves both artifacts')
for x in passed:print('PASS',x)
