"""Optional Linux test for the native package witness, not guest runtime code."""
import os
import select
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

# A guest that reports entering its real namespace, then sleeps in a syscall.
SOURCE = """.global _start
_start:
 mov $1,%eax; mov $1,%edi; lea armed(%rip),%rsi; mov $1,%edx; syscall
 again: mov $34,%eax; syscall; jmp again
.section .rodata
armed: .byte 33
"""
def main():
    oracle = Path(__file__).with_name("package-native.py")
    with tempfile.TemporaryDirectory() as d:
        root = Path(d)
        for name in ("dev", "usr/bin"):
            (root / name).mkdir(parents=True)
        (root / "dev/tty").touch()
        subprocess.run(["as", "--64", "-o", str(root/"test.o"), "-"], input=SOURCE.encode(), check=True)
        subprocess.run(["ld", "-m", "elf_x86_64", "--build-id=none", "-o", str(root/"usr/bin/wait"), str(root/"test.o")], check=True)
        wrapper = subprocess.Popen([sys.executable,str(oracle),str(root),"wait"],
                                   stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, start_new_session=True)
        childfd = None
        try:
            if not select.select([wrapper.stdout], [], [], 3)[0] or wrapper.stdout.read(1) != b"!":
                raise RuntimeError("namespace guest did not start")
            children = Path(f"/proc/{wrapper.pid}/task/{wrapper.pid}/children").read_text().split()
            if len(children) != 1: raise RuntimeError("expected one owned namespace leader")
            childfd = os.pidfd_open(int(children[0]))
            wrapper.kill(); wrapper.wait(timeout=2)  # the real outer timeout kills its direct child
            if not select.select([childfd], [], [], 2)[0]:
                raise RuntimeError("namespace guest survived witness timeout")
            if not select.select([wrapper.stdout], [], [], 1)[0] or wrapper.stdout.read() != b"":
                raise RuntimeError("guest transport remained open")
            print("native witness timeout: namespace leader retired, output closed")
        finally:
            if childfd is not None:
                if not select.select([childfd], [], [], 0)[0]:
                    signal.pidfd_send_signal(childfd, signal.SIGKILL)
                os.close(childfd)
            if wrapper.poll() is None:
                wrapper.kill(); wrapper.wait(timeout=2)

if __name__ == "__main__":
    main()
