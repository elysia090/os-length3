"""Linux PTY/termios adapter for prompt-owner.integration.ts. All children and files are private."""
import fcntl, json, os, select, signal, struct, subprocess, sys, termios, time, tty
from pathlib import Path

driver, prompt, mode = sys.argv[1:]
outer, frontend = os.openpty()
peer, inside = os.openpty()
tty.setraw(inside)
original = termios.tcgetattr(frontend)
flags = fcntl.fcntl(peer, fcntl.F_GETFL)
output_read, output_write = os.pipe2(os.O_CLOEXEC) if mode == "stalled-term" else (-1, -1)
proc = subprocess.Popen([driver, mode, prompt, str(peer), os.ttyname(inside)],
    stdin=frontend, stdout=output_write if output_write >= 0 else subprocess.PIPE,
    stderr=subprocess.PIPE, pass_fds=(peer,), start_new_session=True)

def until(what, condition):
    deadline = time.monotonic() + 6
    while not condition():
        if proc.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError("did not reach " + what)
        time.sleep(.004)

def available(fd):
    return struct.unpack("i", fcntl.ioctl(fd, termios.FIONREAD, struct.pack("i", 0)))[0]

def alive(pid):
    try: os.kill(int(pid), 0)
    except ProcessLookupError: return False
    return True

try:
    startup = mode.startswith("startup-")
    until("fixture owns its children", lambda: Path("owner").exists() and Path("guest").exists()
          and (startup or termios.tcgetattr(frontend) != original)
          and len(Path("owner").read_text().split()) == (1 if startup else 2))
    pids = Path("owner").read_text().split()
    received = bytearray()
    capacity = None
    resized = False
    stalled_bytes = None
    if startup:
        Path("wait").touch()
        if mode == "startup-stop": proc.send_signal(signal.SIGTERM)
        else: Path("write").touch()
    elif mode == "pending":
        # The caller requests a normal stop *before* the owner's first wait. The guest is idle.
        proc.send_signal(signal.SIGTERM)
        Path("wait").touch()
    elif mode == "holder-int":
        Path("wait").touch()
        os.kill(int(pids[1]), signal.SIGINT)
    else:
        Path("wait").touch()
        if mode == "drain":
            os.close(inside)
            inside = -1
        Path("write").touch()
        if mode == "stalled-term":
            # The holder can only write on POLLOUT. Pipe slots may fill before their
            # nominal byte capacity, so read readiness from the real write descriptor.
            capacity = fcntl.fcntl(output_write, fcntl.F_GETPIPE_SZ)
            write_poll = select.poll()
            write_poll.register(output_write, select.POLLOUT)
            def congested():
                return not write_poll.poll(0) and available(output_read)>0 and available(peer)>0 and all(alive(p) for p in pids)
            until("nonwritable output pipe and live producers", congested)
            size = struct.pack("HHHH", 37, 113, 0, 0)
            fcntl.ioctl(frontend, termios.TIOCSWINSZ, size)
            os.kill(int(pids[1]), signal.SIGWINCH)
            until("resize under output backpressure", lambda: fcntl.ioctl(inside, termios.TIOCGWINSZ, bytes(8))==size)
            resized = True
            until("still backpressured after resize", congested)
            stalled_bytes = available(output_read)
            proc.send_signal(signal.SIGTERM)
            proc.wait(timeout=8)  # Never drain stdout until owner and holder have exited.
            os.close(output_write)
            output_write = -1
            os.set_blocking(output_read, False)
            while chunk := os.read(output_read, 64 * 1024):
                received.extend(chunk)
        if mode == "held":
            # The real guest has exited, but this controlled peer is still open. Normal completion
            # would keep the real holder; explicit HUP must release it without losing terminal state.
            guest = Path("guest").read_text()
            def delivered():
                if len(received) < 4096 and select.select([proc.stdout], [], [], 0)[0]:
                    received.extend(os.read(proc.stdout.fileno(), 4096-len(received)))
                return len(received)==4096 and not alive(guest) and alive(pids[1])
            until("guest collected, tail delivered and holder still live", delivered)
            proc.send_signal(signal.SIGHUP)
    tail, err = proc.communicate(timeout=8)
    data = bytes(received) + (tail or b"")
    print(json.dumps(dict(code=proc.returncode, bytes=len(data), exact=data==b"Q"*len(data),
        pending=Path("pending").exists() and Path("pending").read_text()=="yes",
        capacity=capacity, resized=resized, stalledBytes=stalled_bytes, pids=pids, gone=all(not alive(p) for p in pids),
        tty=termios.tcgetattr(frontend)==original, flags=fcntl.fcntl(peer,fcntl.F_GETFL)==flags,
        mask=Path("mask").read_text(), stderr=err.decode())))
finally:
    if proc.poll() is None:
        try: os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        proc.wait()
    termios.tcsetattr(frontend, termios.TCSANOW, original)
    for fd in (outer,frontend,peer,inside,output_read,output_write):
        if fd >= 0: os.close(fd)
