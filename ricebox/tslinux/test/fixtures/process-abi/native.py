"""Own Linux child processes only. Capture the kernel's raw waitpid status
and the parent-held ordinary open descriptions; never infer a signal from 128+n."""
import json
import os
from pathlib import Path
import signal
import shutil
import sys
import tempfile
import time

client, bash = map(os.path.abspath, sys.argv[1:3])
script = 'trap "echo bash-signal" USR1; kill -USR1 "$$"; echo after; exit 37'
root = Path(tempfile.mkdtemp(dir=sys.argv[3]))
children = {}
def start(exe, args, label, stdin=b'', inherited=False, ordinary_home=False):
    d = root / label
    d.mkdir()
    (d/'stdin').write_bytes(stdin)
    files = [open(d/'stdin','rb'), open(d/'stdout','w+b'), open(d/'stderr','w+b')]
    shared=None
    if inherited:
        (d/'inherited').write_bytes(b'R')
        shared=open(d/'inherited','rb')
    pid = os.fork()
    if pid == 0:
        try:
            for fd,f in enumerate(files):
                os.dup2(f.fileno(),fd,inheritable=True)
            if shared:
                os.dup2(shared.fileno(),12,inheritable=False)
                os.dup2(shared.fileno(),13,inheritable=True)
            if ordinary_home:
                # Open only our generated ELF before changing UID. Relative
                # fixture names live in the owned directory, even if run as root.
                binary=os.open(exe,os.O_RDONLY)
                os.chdir(d)
                if os.geteuid()==0:
                    os.chown('.',1000,1000);os.setgroups([]);os.setgid(1000);os.setuid(1000)
                os.execve(binary,args,{})
            os.execve(exe,args,{'LC_ALL':'C','PATH':'/bin'} if exe==bash else {})
        except BaseException:
            os._exit(125)
    children[pid]=(d,files,shared)
    return pid

def wait(pid):
    actual,raw=os.waitpid(pid,0);assert actual==pid
    d,files,shared=children.pop(pid)
    offsets=[os.lseek(f.fileno(),0,os.SEEK_CUR) for f in files]
    for f in files:f.close()
    authority={}
    if shared:
        authority={'inheritedOffset':os.lseek(shared.fileno(),0,os.SEEK_CUR)}
        shared.close()
    return {**authority,'status':raw,'stdinOffset':offsets[0], 'offsets':offsets[1:],
            'stdout':list((d/'stdout').read_bytes()),'stderr':list((d/'stderr').read_bytes())}

def until_waiting(pid,nr):
    until=time.monotonic()+6
    while time.monotonic()<until:
        sampled=Path(f'/proc/{pid}/syscall').read_text().split()
        if sampled and (sampled[0]==str(nr) or (nr=='userspace' and sampled[0] in ('running','-1'))):return
        time.sleep(.001)
    raise RuntimeError(f'own receiver did not enter Linux syscall {nr}')

def deadline(*ignored):
    raise TimeoutError('owned Linux comparison did not terminate')
signal.signal(signal.SIGALRM,deadline)
signal.alarm(16)
try:
    page=root/'two-pages';page.write_bytes(bytes(4096)+b'mapped!')
    r,s=str(root/'receiver.id'),str(root/'sender.id')
    normal=wait(start(client,['/usr/bin/process-abi','normal',str(page)],'normal',b'abc',True))
    receiver=start(client,['/usr/bin/process-abi','receive',r,s],'receiver')
    until_waiting(receiver,271)
    sender=start(client,['/usr/bin/process-abi','send',r,s],'sender')
    pair=[wait(receiver),wait(sender)]
    after=wait(start(client,['/usr/bin/process-abi','retired',r,s],'retired'))
    busyready,busysender=str(root/'busy.id'),str(root/'second.id')
    busy=start(client,['/usr/bin/process-abi','busy',busyready,busysender],'busy')
    while not Path(busyready).exists() or Path(busyready).stat().st_size!=4:time.sleep(.001)
    until_waiting(busy,'userspace')
    peer=start(client,['/usr/bin/process-abi','send',busyready,busysender],'send-busy')
    busy_pair=[wait(busy),wait(peer)]
    hold=start(client,['/usr/bin/process-abi','hold'],'hold')
    term=start(client,['/usr/bin/process-abi','term'],'fatal')
    fatal=[wait(hold),wait(term)]
    explicit=wait(start(client,['/usr/bin/process-abi','exit143'],'explicit'))
    duplicate=wait(start(client,['/usr/bin/process-abi','dup'],'dup',b'AB'))
    created=wait(start(client,['/usr/bin/process-abi','created','a','b','c'],'created',ordinary_home=True))
    redirect_script='''trap 'printf "caught\\n" >&2' USR2; printf 'start\\n'; kill -USR2 "$$"; printf 'end\\n'; exit 72'''
    redirect=wait(start(bash,['/bin/bash','--noprofile','--norc','-c',redirect_script],'redirect'))
    disposition=wait(start(client,['/usr/bin/process-abi','disposition'],'disposition'))
    wait_order=wait(start(client,['/usr/bin/process-abi','wait-order'],'wait-order'))
    wait_disposition=wait(start(client,['/usr/bin/process-abi','wait-disposition'],'wait-disposition'))
    ns=shutil.which('unshare')
    if not ns:raise RuntimeError('util-linux unshare required for real namespace PID 1')
    init=wait(start(ns,[ns,'--user','--map-root-user','--pid','--fork','--',client,'init-default'],'init'))
    shell=wait(start(bash,['/bin/bash','--noprofile','--norc','-c',script],'bash'))
    print(json.dumps(dict(normal=normal,pair=pair,after=after,busy=busy_pair,fatal=fatal,explicit=explicit,dup=duplicate,created=created,redirect=redirect,disposition=disposition,waitDisposition=wait_disposition,waitOrder=wait_order,init=init,shell=shell,blockedAt=271)))
finally:
    signal.alarm(0)
    for pid in list(children):
        try:os.kill(pid,signal.SIGKILL)
        except ProcessLookupError:pass
        wait(pid)
