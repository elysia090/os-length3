"""Linux-only independent shell oracle. No host files are visible after exec."""
import ctypes
import os
import resource
import select
import signal
import sys
from pathlib import Path


def main(root, argv):
    # A fresh mount + PID namespace belongs only to this child. Mapping the
    # caller to 65534 makes guest identity reproducible without host root.
    uid, gid = os.getuid(), os.getgid()
    # os.unshare needs Python 3.12. The flags are user, mount and PID namespace.
    if ctypes.CDLL(None, use_errno=True).unshare(0x10000000 | 0x20000 | 0x20000000):
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    Path("/proc/self/setgroups").write_text("deny")
    Path("/proc/self/uid_map").write_text(f"65534 {uid} 1")
    Path("/proc/self/gid_map").write_text(f"65534 {gid} 1")
    mount = ctypes.CDLL(None, use_errno=True).mount

    def bind(src, dst, flags):
        if mount(src, os.fsencode(dst), None, flags, None):
            err = ctypes.get_errno()
            raise OSError(err, os.strerror(err))

    bind(None, "/", (1 << 18) | 16384)  # MS_PRIVATE | MS_REC, never propagate a mount
    bind(b"/dev/tty", root / "dev/tty", 4096)  # genuine Linux device with no controlling tty
    # PID 1 sees its parent as PID 0 in the child namespace. Inherit a pidfd
    # so we can close the parent-death registration race without getppid().
    parent = os.pidfd_open(os.getpid())
    pid = os.fork()
    if pid:
        os.close(parent)
        _, status = os.waitpid(pid, 0)
        if os.WIFSIGNALED(status):
            raise RuntimeError(f"native shell terminated by signal {os.WTERMSIG(status)}")
        return os.WEXITSTATUS(status)
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(1, signal.SIGKILL, 0, 0, 0):  # PR_SET_PDEATHSIG
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    monitor = select.poll()
    monitor.register(parent, select.POLLIN)
    if monitor.poll(0):
        os._exit(125)  # the wrapper died before prctl; never start the guest
    os.close(parent)
    # If the wrapper times out, loss of this namespace's init also tears down
    # its remaining processes. No host process group is inspected or killed.
    os.setsid()
    os.chroot(root)
    os.chdir("/")
    assert os.getpid() == os.getpgrp() == os.getsid(0) == 1
    assert os.getuid() == os.getgid() == 65534
    resource.setrlimit(resource.RLIMIT_NPROC, (1, 1))
    resource.setrlimit(resource.RLIMIT_NOFILE, (64, 64))
    os.execve("/usr/bin/" + argv[0], argv, {})


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]).resolve(strict=True), sys.argv[2:]))
