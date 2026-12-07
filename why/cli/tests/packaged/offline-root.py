"""Run a fresh extracted Linux package in a loopback-only network namespace.

Both installed old roots and any cached native projection must be unnecessary.
The archive is the only program/root source. Host zstd is test-only, for an
independent Bash/BusyBox ELF digest directly from the standalone packs.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import uuid
import zipfile

bundle, standalone, work = (Path(p).resolve() for p in sys.argv[1:])
work.mkdir()
package = work / 'WHY package'
with zipfile.ZipFile(bundle) as z:
    z.extractall(package)
for basename in ['why-local','why','prompt','muk']:
    (package/basename).chmod(0o755)
source = standalone/'payload/guest'
manifest = json.loads((standalone/'payload/manifest.json').read_bytes())
expected = manifest['guest']['indexSha256']
index_file = package/'ricebox-index.json'
raw = index_file.read_bytes()
assert hashlib.sha256(raw).hexdigest()==expected
assert raw==(source/f'index-{expected}.json').read_bytes()
index = json.loads(raw)
receipt=json.loads((package/'site/ricebox-dependency.json').read_bytes())
assert all(receipt['guest'][k]==manifest['guest'][k] for k in receipt['guest'])
sha=lambda b:hashlib.sha256(b).hexdigest()
packs = package/'site/webroot/packs'
for p in index['packs']:
    with (source/'packs'/p['name']).open('rb') as a,(packs/p['name']).open('rb') as b:
        assert hashlib.file_digest(a,'sha256').hexdigest()==hashlib.file_digest(b,'sha256').hexdigest()
def decoded(path):
    r=next(f for f in index['files'] if f['path']==path)
    with (source/'packs'/index['packs'][r['pack']]['name']).open('rb') as f:
        f.seek(r['at']); v=f.read(r['len'])
    return v if r.get('raw') else subprocess.run(['/usr/bin/zstd','-dc'],input=v,capture_output=True,check=True).stdout
wanted = {n:sha(decoded(n)) for n in ['/usr/bin/bash','/usr/bin/busybox','/etc/os-release']}
home=work/'home'; home.mkdir(mode=0o700)
state=work/'newstate'
env=dict(HOME=str(home), WHY_HOME=str(state), PATH='/usr/bin:/bin', TMPDIR=str(home), WHY_PLAIN='1',
         TERM='dumb', WHY_LANG='en', LC_ALL='C.UTF-8', WHY_KEYRING='off', WHY_RESERVE='0',
         WHY_REMOTE='http://127.0.0.1:9', XDG_DATA_HOME=str(home/'data'),XDG_CONFIG_HOME=str(home/'config'))
def r(args, expected_status, section, input=b'', reason=None):
    t0=time.monotonic()
    p=subprocess.run([package/'why',*args],env=env,cwd=home,input=input,capture_output=True,timeout=75)
    data={'case':section,'rc':p.returncode,'stdout':p.stdout.decode(),'stderr':p.stderr.decode(),'wallMs':round(1000*(time.monotonic()-t0))}
    print(json.dumps(data),flush=True)
    assert p.returncode==expected_status,data
    if reason is not None: assert reason in data['stderr'],data
    return p.stdout.decode()
assert not state.exists()
v = json.loads(r(['version','--json'],0,'package reports pin'))
assert v['version']=='0.0.1' and v['root']['sha256']==manifest['guest']['rootSha256'] and v['rootIndexSha256']==expected
assert not (state/'system').exists()
r(['repo','new','audit','--json'],0,'scratch repo')
nonce = uuid.uuid4().hex
script = ('set -eu; sha256sum /usr/bin/bash /usr/bin/busybox /etc/os-release; '
          'test "$(readlink /bin)" = usr/bin; test "$(stat -c %a /usr/bin/bash)" = 755; '
          'printf "%s\\n" "$1" | tee proof.txt; exit 37')
got=r(['prompt','audit','--','/bin/bash','-c',script,'root-check',nonce],37,'native sees the same indexed file bytes')
assert got.splitlines()[-1]==nonce and dict((name,digest) for digest,name in [l.split() for l in got.splitlines()[:-1]])==wanted
assert (state/'repos/audit/proof.txt').read_text()==nonce+'\n'
assert not (state/'system').exists()
def denied(label, reason):
    args=['prompt','audit','--','/usr/bin/bash','-c','touch incorrect-launch.txt']
    r(args,1,label,reason=reason)
    assert not (state/'repos/audit/incorrect-launch.txt').exists()
    assert json.loads(r(['prompt','ls','--json'],0,'nothing started'))==[]
    lease=state/'packaged-root-work'
    assert not lease.exists() or not list(lease.iterdir())
assert not list((state/'packaged-root-work').iterdir())
# Simulated unrelated legacy root in the selection's old state location. It
# is not a cache of the package root and must not be seen by the new binary.
system=state/'system'; system.mkdir()
legacy=system/'old-other-root'; legacy.mkdir()
(legacy/'root').mkdir()
(legacy/'installed.json').write_text(json.dumps({'name':'legacy (fixture)','version':'0.6.5',
    'sha256':'ec84d6a4f34359f322726e323e294b03987a19b1aa544563c846ca1a83060ee3','files':0,'bytes':0}))
(system/'current').symlink_to(legacy.name)
saved=index_file.with_suffix('.withheld')
index_file.rename(saved)
try:
    denied('missing-package-index, legacy selection exists', 'Ricebox package ricebox-index.json')
finally: saved.rename(index_file)
index_file.write_bytes(raw[:-1]+b'x')
try:
    denied('changed-package-index, legacy selection exists', 'index SHA-256 mismatch')
finally: index_file.write_bytes(raw)
name=next(p['name'] for p in index['packs'] if p['bytes']>0)
f=packs/name; saved=f.with_suffix('.withheld'); f.rename(saved)
try:
    denied('missing-pack, legacy selection exists', f'Ricebox package site/webroot/packs/{name}')
    bad=saved.read_bytes()
    damaged=bytearray(bad); damaged[-1]^=1; f.write_bytes(damaged)
    denied('changed stored range, same length', 'range SHA-256 mismatch')
finally:
    f.unlink(missing_ok=True);saved.rename(f)
r(['root','fetch','--json'],1,'package cannot fetch an alternative root')
r(['root','use','debian','--json'],1,'package cannot switch root')
r(['root','install','missing.tar.zst','--json'],1,'package cannot activate another archive')
print(json.dumps(dict(native=True,guestPins=manifest['guest'],rootFiles=len(index['files']),packs=len(index['packs']),
  runtimeRootArchive=False,externalNetwork=False,commandExit=37,expectedBytes=wanted)),flush=True)
