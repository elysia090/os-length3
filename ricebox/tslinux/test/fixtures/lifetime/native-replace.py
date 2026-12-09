"""A regular child stays on its installed ELF while a canonical path changes."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
base,one,two=map(Path,sys.argv[1:4])
chmod_case=sys.argv[4:] == ["chmod"]
live=base/'selected'
staged=base/'replacement'
shutil.copy2(one,live)
shutil.copy2(two,staged)
p=subprocess.Popen([live,'wait'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
try:
    until=time.monotonic()+4
    while True:
        call=Path(f'/proc/{p.pid}/syscall').read_text().split()
        if len(call)>1 and call[0]=='0' and int(call[1],0)==0:break
        if p.poll() is not None or time.monotonic()>until:raise RuntimeError('own original ELF did not enter stdin read')
        time.sleep(.001)
    if chmod_case: live.chmod(0o444)
    else: os.replace(staged,live)
    out,err=p.communicate(b'x',timeout=3)
    report=dict(blockedIn=0,existing=[p.returncode,out.decode(),err.decode()])
    try:
        fresh=subprocess.run([live],capture_output=True,timeout=3)
        report['fresh']=[fresh.returncode,fresh.stdout.decode(),fresh.stderr.decode()]
    except PermissionError as e:
        report['freshErrno']=e.errno
    print(json.dumps(report))
finally:
    if p.poll() is None:p.kill();p.wait()
