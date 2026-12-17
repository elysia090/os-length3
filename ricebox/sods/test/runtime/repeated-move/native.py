"""Build ordinary private test ELFs and observe this process's own Linux child.
No Sods code, expected copy formula, timing measurement or simulator is used.
"""
import ctypes, errno, hashlib, json, os, resource, signal, subprocess, sys
from pathlib import Path

OUT = Path(sys.argv[1]); OUT.mkdir(parents=True, exist_ok=True)
SINGLESTEP, GETREGS, GETSIGINFO = 9, 12, 0x4202
libc = ctypes.CDLL(None, use_errno=True)
libc.ptrace.restype = ctypes.c_long
def trace(request, pid, p=None):
    if libc.ptrace(request, pid, None, p) == -1:
        e=ctypes.get_errno(); raise OSError(e, os.strerror(e))
def stopped(pid):
    _,status=os.waitpid(pid,0)
    if not os.WIFSTOPPED(status):
        raise RuntimeError(f"unexpected child status {status}")
    return os.WSTOPSIG(status)
regnames = "r15 r14 r13 r12 rbp rbx r11 r10 r9 r8 rax rcx rdx rsi rdi orig_rax rip cs eflags rsp ss fs_base gs_base ds es fs gs".split()
class Regs(ctypes.Structure):
    _fields_=[(name, ctypes.c_ulonglong) for name in regnames]
def regs(pid):
    r=Regs(); trace(GETREGS,pid,ctypes.byref(r)); return r
def observe(file, sym, data):
    child=os.fork()
    if not child:
        try:
            resource.setrlimit(resource.RLIMIT_CORE,(0,0))
            trace(0,0); os.execve(str(file),[str(file)],{})
        finally: os._exit(120)
    fd=None
    try:
        assert stopped(child)==signal.SIGTRAP
        fd=os.open(f"/proc/{child}/mem",os.O_RDONLY)
        for _ in range(100):
            r=regs(child)
            if r.rip==sym["repeat_here"]: break
            trace(SINGLESTEP,child); assert stopped(child)==signal.SIGTRAP
        else: raise AssertionError("fixture never reached REP")
        states=[]; fault=None
        for _ in range(1026):
            r=regs(child)
            buf=os.pread(fd,4096,data); assert len(buf)==4096
            states.append({"pc":r.rip,"cx":r.rcx,"si":r.rsi,"di":r.rdi,
                           "flags":r.eflags & 0xC5,"df":bool(r.eflags & 0x400),
                           "fs":r.fs_base,"ram":hashlib.sha256(buf).hexdigest()})
            if r.rip==sym["after_repeat"]: break
            assert r.rip==sym["repeat_here"]
            trace(SINGLESTEP,child); sig=stopped(child)
            if sig==signal.SIGSEGV:
                info=ctypes.create_string_buffer(128); trace(GETSIGINFO,child,ctypes.byref(info))
                r=regs(child); fault={"addr":int.from_bytes(info.raw[16:24],"little"),
                    "pc":r.rip,"cx":r.rcx,"si":r.rsi,"di":r.rdi,
                    "ram":hashlib.sha256(os.pread(fd,4096,data)).hexdigest()}
                break
            assert sig==signal.SIGTRAP
        else: raise AssertionError("excess REP steps")
        return states,fault
    finally:
        if fd is not None: os.close(fd)
        os.kill(child,signal.SIGKILL); os.waitpid(child,0)
def run(case,w,s,d,n,back,extra="",op=None,custom=None):
    data=bytearray((i*37+i//11+53)&255 for i in range(4096))
    marker=bytes.fromhex("d94da65f322febc29a4800a588a1dc93a267b94e3d4dc301253dd580c7c36412")
    data[1600:1632]=bytes([0])+marker[1:]
    bpath=OUT/(case+".bin");bpath.write_bytes(data)
    movop=op or {1:"rep movsb",2:"rep movsw",4:"rep movsl",8:"rep movsq"}[w]
    reginit=f"lea buf+{s}(%rip),%rsi\nlea buf+{d}(%rip),%rdi" if n else "mov $0x8000,%esi\nmov $0xa000,%edi"
    code=f""".global _start,repeat_here,after_repeat,buf
.text
_start:
 movb $0xd9,buf+1600(%rip)
 {reginit}
 {extra}
 mov ${n},%ecx
 xor %eax,%eax
 {"std" if back else "cld"}
repeat_here:
 {movop}
after_repeat:
 cld
 mov $1,%eax
 mov $1,%edi
 lea buf(%rip),%rsi
 mov $4096,%edx
 syscall
 mov $60,%eax
 mov $37,%edi
 syscall
.data
.p2align 12
buf: .incbin "{bpath}"
"""
    if custom: code+=custom
    asm=OUT/(case+".s"); obj=OUT/(case+".o");elf=OUT/case
    asm.write_text(code)
    subprocess.run(["as","--64","-o",obj,asm],check=True)
    subprocess.run(["ld","--build-id=none","-o",elf,obj],check=True)
    symbols={p[2]:int(p[0],16) for line in subprocess.check_output(["nm","-n",elf],text=True).splitlines() if len(p:=line.split())==3}
    states,fault=observe(elf,symbols,symbols["buf"])
    if fault is None:
        p=subprocess.run([elf],capture_output=True,timeout=4)
        assert p.returncode==37 and p.stderr==b"" and len(p.stdout)==4096
        assert hashlib.sha256(p.stdout).hexdigest()==states[-1]["ram"]
    return {"case":case,"width":w,"count":n,"marker":marker.hex(),"data":symbols["buf"],
            "states":states,"fault":fault}
def main():
    cases=[("unaligned-forward",4,80,85,256,False),("unaligned-backward",4,2900,2895,256,True),
           ("bytes-forward",1,80,81,256,False),("subelement-scalar",4,80,81,40,False),
           ("reverse-scalar",4,2900,2899,40,True),("next-page",1,4093,4094,3,False),
           ("zero-count",4,80,85,0,False)]
    bundle=[run(*test) for test in cases]
    wrap = """movabs $(buf+4294967296),%rdi
      mov $4096,%esi
      mov $3,%edx
      mov $0x32,%r10d
      mov $-1,%r8
      xor %r9d,%r9d
      mov $9,%eax
      syscall
      movw $0x2211,1(%rax)
      lea buf+3(%rip),%rsi
      mov $0x1002,%edi
      mov $158,%eax
      syscall
      mov $0xfffffffe,%esi
      lea buf+10(%rip),%rdi
      """
    bundle.append(run("fs-addr32-wrap",1,80,85,4,False,wrap,".byte 0x64,0x67,0xf3,0xa4"))
    bundle.append(run("two-frames",4,4096+80,85,128,False,custom=".fill 4096,1,0x5e\n"))
    bundle.append(run("negative-directional-distance",4,100,96,64,False))
    protect="""lea buf(%rip),%rdi
      mov $4096,%esi
      mov $7,%edx
      mov $10,%eax
      syscall
      lea buf+80(%rip),%rsi
      lea buf+85(%rip),%rdi
      """
    bundle.append(run("executable-page-scalar",4,80,85,40,False,protect))
    (OUT/"native.json").write_text(json.dumps(bundle,separators=(",",":"))+"\n")
if __name__=="__main__": main()
