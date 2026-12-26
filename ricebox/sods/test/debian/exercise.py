"""Measure real guest commands through COM1 after the PID 1 witness."""

import re
import subprocess
import tempfile
from pathlib import Path

from verify import need


def helper():
    with tempfile.TemporaryDirectory() as path:
        obj = Path(path) / "check.o"
        elf = Path(path) / "check"
        subprocess.run(["as", "--64", "-o", obj, Path(__file__).with_name("guest-check.S")], check=True)
        subprocess.run(["ld", "-s", "-z", "noseparate-code", "-o", elf, obj], check=True)
        return "".join(f"\\{b:03o}" for b in elf.read_bytes())


def measure(tx, expect, nonce, wire, times, root_device=None):
    results = {}
    tag = nonce.encode()

    def run(name, body, status=0, interrupt=False):
        # Shell echo cannot match a completed line. The host timer starts
        # after reception of the command, excluding time spent typing it.
        begin, end = name + "Start", name + "End"
        command = (
            "read a rest </proc/uptime; printf '\\nA[%s] %s\\n' \"$tag\" \"$a\"; "
            + body
            + "; rc=$?; read b rest </proc/uptime; printf '\\nB[%s] %s %s\\n' \"$tag\" \"$rc\" \"$b\"\r"
        )
        tx(command.encode())
        start = expect(rb"(?m)^A\[" + tag + rb"\] ([0-9.]+)\r*\n", begin)
        if interrupt:
            expect(rb"(?m)^LOOP\[" + tag + rb"\]\r*\n", "interruptSent")
            tx(b"\x03")
        done = expect(rb"(?m)^B\[" + tag + rb"\] (\d+) ([0-9.]+)\r*\n", end)
        result = {
            "hostSeconds": round(times[end]["hostSeconds"] - times[begin]["hostSeconds"], 6),
            "guestSeconds": round(float(done[2]) - float(start[1]), 2),
            "serialBytes": done.start() - start.end(),
            "status": int(done[1]),
        }
        results[name] = result
        need(int(done[1]) == status, f"{name}: expected {status}, got {done[1]!r}")
        return bytes(wire[start.end():done.start()])

    run("sleep5", "sleep 5")
    need(4.98 <= results["sleep5"]["guestSeconds"] <= 5.1, "guest sleep did not last five seconds")
    program = helper()
    # Stay below the installer shell's input line limit, even with echo.
    for i in range(0, len(program), 512):
        redirect = ">" if i == 0 else ">>"
        run(f"load{i}", f"printf '{program[i:i+512]}' {redirect} /run/check")
    run("installCheck", f"chmod 755 /run/check && test $(wc -c </run/check) = {len(program)//4}")
    run("interrupt", """/run/check /bin/sh -c 'echo "LOOP[$1]"; while :; do :; done' sh "$tag" </dev/ttyS0""",
        status=130, interrupt=True)
    results["interrupt"]["ctrlCSeconds"] = round(
        times["interruptEnd"]["hostSeconds"] - times["interruptSent"]["hostSeconds"], 6
    )

    def diagnostics(name):
        ring = run(name, "dmesg")
        need(b"Linux version " in ring, "kernel ring buffer unavailable")
        need(not re.search(rb"(?i)rcu: .*stall|soft lockup|clocksource.*unstable|unhandled fault|BUG:|WARNING:", ring),
             "kernel diagnostic in dmesg")

    diagnostics("dmesg")
    run("fork", 'x="$tag"; (x=child; test "$x" = child) && test "$x" = "$tag"')
    for name in ("exec100", "exec100Again"):
        run(name, "i=0; while [ $i -lt 100 ]; do /bin/true || break; i=$((i+1)); done; test $i = 100")
    run("pipe", 'test "$(printf pipe | cat | cat)" = pipe')
    run("nullFault", "/run/check", status=139)

    def transfer(name, command, mib):
        output = run(name, "dd bs=1048576 " + command)
        need(f"{mib}+0 records out".encode() in output, f"{name}: short transfer")

    transfer("zero512MiB", "if=/dev/zero of=/dev/null count=512", 512)
    if root_device:
        transfer("root64MiB", f"if={root_device} of=/dev/null count=64", 64)
    run("mountScratch", "mount -t tmpfs -o size=80m tmpfs /tmp")
    transfer("write64MiB", "if=/dev/zero of=/tmp/zero count=64", 64)
    transfer("read64MiB", "if=/tmp/zero of=/dev/null", 64)
    run("wc64MiB", "test $(wc -c </tmp/zero) = 67108864")
    run("syncReadback", 'printf "%s" "$tag" >/tmp/sample && sync && test "$(cat /tmp/sample)" = "$tag"')
    run("finish", "umount /tmp && rm /run/check && /bin/true")
    diagnostics("dmesgAfter")
    return results
