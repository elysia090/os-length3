"""Observe the pinned installer or the prepared direct-boot image over COM1."""

import argparse
import hashlib
import json
import os
import re
import secrets
import selectors
import subprocess
import tempfile
import time
from pathlib import Path

from verify import PIN, direct_profile, need, pinned_bytes, verify


def printed(message):
    # Shell xtrace echoes the argument to echo before executing it. Only the
    # exact line written by the real command can count as a stage.
    return rb"(?m)^" + re.escape(message.encode()) + rb"\r*\n"


def result_lines(nonce, version=None):
    n, e = re.escape(nonce.encode()), PIN["expect"]
    argv = re.escape((" ".join(e["pid1Argv"]) + " ").encode())
    return (
        rb"(?m)^PID\["
        + n
        + rb"\]:"
        + argv
        + rb"\|(\d+)\|"
        + re.escape((version or PIN["kernelVersion"]).encode())
        + rb"\r*\n",
        printed("VAL[" + nonce + "]:" + str(e["childValue"])),
        printed("RC[" + nonce + "]:" + str(e["childStatus"])),
    )


def child_pid(match):
    pid = int(match.group(1))
    need(pid > 1, "second shell must be a real child, not PID1")
    return pid


def launch(root, vm):
    if vm is None:
        return ["node", Path(__file__).with_name("probe.mjs"), root, "--stdio"]
    return [
        vm,
        "-machine",
        "pc,accel=tcg",
        "-cpu",
        "max",
        "-smp",
        "1",
        "-m",
        "512",
        "-display",
        "none",
        "-nodefaults",
        "-monitor",
        "none",
        "-nic",
        "none",
        "-serial",
        "stdio",
        "-no-reboot",
        "-kernel",
        root / "linux",
        "-initrd",
        root / "initrd.gz",
        "-append",
        PIN["commandLine"],
    ]


def observe(folder, vm, output, seconds, direct=False, exercise=False):
    engine = "Sods Wasm" if vm is None else "QEMU TCG PC"
    if direct:
        need(vm is None, "direct boot requires the Sods board")
        proof = json.loads((folder / "boot.json").read_bytes())
        need(proof == direct_profile(proof["kernel"], proof["ramBytes"] >> 20), "unexpected boot profile")
        need(not exercise or proof["ramBytes"] >= (128 << 20), "--exercise needs --ram 128")
    else:
        proof = verify(folder)
    version = proof["kernelVersion"] if direct else PIN["kernelVersion"]
    nonce = secrets.token_hex(9)
    wire = bytearray()
    with tempfile.TemporaryDirectory() as scratch, output.open("xb", buffering=0) as capture:
        root = Path(scratch)
        if direct:
            # Pass the same manifest bytes used for the report to the observer.
            cmd = launch(folder, vm) + ["--direct", json.dumps(proof)]
        else:
            for name in ("linux", "initrd.gz"):
                (root / name).write_bytes(pinned_bytes(folder, name))
            cmd = launch(root, vm)
        start = time.monotonic()
        end = start + seconds
        process = subprocess.Popen(
            cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0
        )

        def tx(data):
            process.stdin.write(data)
            process.stdin.flush()

        cursor = 0
        times = {}
        with selectors.DefaultSelector() as sel:
            sel.register(process.stdout, selectors.EVENT_READ)

            def expect(pattern, phase):
                nonlocal cursor
                rx = re.compile(pattern)
                while True:
                    match = rx.search(wire, cursor)
                    if match:
                        cursor = match.end()
                        times[phase] = {
                            "serialEnd": cursor,
                            "hostSeconds": round(time.monotonic() - start, 6),
                        }
                        return match
                    remain = end - time.monotonic()
                    need(remain > 0 and sel.select(remain), f"{engine} timeout before {phase}")
                    block = os.read(process.stdout.fileno(), 16384)
                    if not block:
                        detail = process.stderr.read().decode(errors="replace")
                        raise RuntimeError(f"{engine} stopped before {phase}: {detail}")
                    need(len(wire) + len(block) <= 2 * 1024 * 1024, "serial diagnostic limit")
                    wire.extend(block)
                    capture.write(block)

            try:
                if not direct:
                    expect(rb"Linux version " + re.escape(version.encode()) + rb" ", "kernel")
                expect(printed(PIN["expect"]["firstShell"]), "realInitFirstChild")
                # A command typed into the raw console before sh enables its tty
                # can be lost. Wait for the actual shell prompts, not just echo.
                expect(rb"(?:^|[\r\n])[^\r\n#]{0,32}# ", "firstPrompt")
                tx(b"exit\r")
                expect(printed(PIN["expect"]["secondShell"]), "mountedProcSecondChild")
                expect(rb"(?:^|[\r\n])[^\r\n#]{0,32}# ", "secondPrompt")
                # No literal completed result line is sent. stdout/stderr
                # share the virtual UART. Check only the
                # anchored expanded values used below.
                cmd = (
                    "tag=" + nonce + "; p=$(tr '\\000' ' ' </proc/1/cmdline); "
                    'printf \'\\nPID[%s]:%s|%s|%s\\n\' "$tag" "$p" "$$" "$(uname -r)"; '
                    'sh -c \'printf "VAL[%s]:%d\\n" "$1" "$((17+20))"; exit 37\' sh "$tag"; '
                    's=$?; printf \'RC[%s]:%s\\n\' "$tag" "$s"\r'
                ).encode()
                tx(cmd)
                identity, value, status = result_lines(nonce, version)
                shell_pid = child_pid(expect(identity, "pid1AndShell"))
                expect(value, "childResult")
                expect(status, "childExit37")
                if direct:
                    tx(b"cat /proc/mounts\r")
                    expect(rb"(?m)^/dev/(?:root|mtdblock0) / erofs ro[, ]", "rootMount")
                checks = {}
                if exercise:
                    from exercise import measure
                    checks = measure(tx, expect, nonce, wire, times, root_device="/dev/mtdblock0" if direct else None)
                need(not re.search(rb"Kernel panic|BUG:|soft lockup|rcu: .*stall|clocksource: .*unstable", wire),
                     "kernel diagnostic on UART")
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=3)
                process.stderr.close()
                process.stdin.close()
                process.stdout.close()
    return {
        **proof,
        "engine": engine,
        "nonce": nonce,
        "shellPid": shell_pid,
        "childValue": PIN["expect"]["childValue"],
        "childExit": PIN["expect"]["childStatus"],
        "stages": times,
        "wireSHA256": hashlib.sha256(wire).hexdigest(),
        "checks": checks,
        "scope": ("Custom Linux and installer root image, PID 1 and child shells over COM1." if direct
                  else "Installer initramfs, PID 1 and child shells over COM1."),
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    target = cli.add_mutually_exclusive_group()
    target.add_argument("--qemu", default="qemu-system-x86_64")
    target.add_argument("--sods", action="store_true", help="run the SDK probe over its UART")
    target.add_argument("--direct", action="store_true", help="boot a prepared vmlinux and root image on Sods")
    cli.add_argument("--exercise", action="store_true", help="measure guest operations after the second shell")
    cli.add_argument("serial", type=Path)
    cli.add_argument("--timeout", type=int)
    a = cli.parse_args()
    a.sods = a.sods or a.direct
    seconds = a.timeout if a.timeout is not None else (7200 if a.sods else 90)
    need(1 <= seconds <= (86400 if a.sods else 90), "invalid serial timeout")
    need(not a.serial.exists(), "use a new serial output path")
    result = observe(a.folder.resolve(), None if a.sods else a.qemu, a.serial, seconds, a.direct, a.exercise)
    print(json.dumps(result, sort_keys=True))
