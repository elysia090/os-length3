"""Observe the genuine pinned kernel/initramfs through one serial protocol on Sods or QEMU TCG."""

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

from verify import PIN, need, verify


def pinned_bytes(folder, name):
    # Bind the image actually handed to the vCPU to the signed source. The
    # verification step and the RAM builder must not trust a mutable pathname
    # to mean the same bytes on a second open.
    size, digest = PIN["sources"][name]
    with (folder / name).open("rb") as source:
        data = source.read(size + 1)
    need(
        len(data) == size and hashlib.sha256(data).hexdigest() == digest,
        f"source changed before handoff: {name}",
    )
    return data


def printed(message):
    # Shell xtrace echoes the argument to echo before executing it. Only the
    # exact line written by the real command can count as a stage.
    return rb"(?m)^" + re.escape(message.encode()) + rb"\r*\n"


def result_lines(nonce):
    n, e = re.escape(nonce.encode()), PIN["expect"]
    argv = re.escape((" ".join(e["pid1Argv"]) + " ").encode())
    return (
        rb"(?m)^PID\["
        + n
        + rb"\]:"
        + argv
        + rb"\|(\d+)\|"
        + re.escape(PIN["kernelVersion"].encode())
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


def observe(folder, vm, output, seconds):
    engine = "Sods Wasm" if vm is None else "QEMU TCG PC"
    proof = verify(folder)
    nonce = secrets.token_hex(9)
    wire = bytearray()
    with tempfile.TemporaryDirectory() as scratch, output.open("xb") as capture:
        root = Path(scratch)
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
                expect(rb"Linux version " + re.escape(PIN["kernelVersion"].encode()) + rb" ", "kernel")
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
                identity, value, status = result_lines(nonce)
                shell_pid = child_pid(expect(identity, "pid1AndShell"))
                expect(value, "childResult")
                expect(status, "childExit37")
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
        "scope": "Installer initramfs, PID 1 and child shells over COM1.",
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    target = cli.add_mutually_exclusive_group()
    target.add_argument("--qemu", default="qemu-system-x86_64")
    target.add_argument("--sods", action="store_true", help="run the SDK probe over its UART")
    cli.add_argument("serial", type=Path)
    cli.add_argument("--timeout", type=int)
    a = cli.parse_args()
    seconds = a.timeout if a.timeout is not None else (7200 if a.sods else 90)
    need(1 <= seconds <= (86400 if a.sods else 90), "invalid serial timeout")
    need(not a.serial.exists(), "use a new serial output path")
    result = observe(a.folder.resolve(), None if a.sods else a.qemu, a.serial, seconds)
    print(json.dumps(result, sort_keys=True))
