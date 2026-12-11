#!/usr/bin/env python3
"""Observe the genuine pinned kernel/initramfs on an independent 1-vCPU KVM PC."""
import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import secrets
import selectors
import struct
import subprocess
import tempfile
import time

from verify import PIN, need, verify


def pinned_bytes(folder, name):
    # Bind the image actually handed to the vCPU to the signed source. The
    # verification step and the RAM builder must not trust a mutable pathname
    # to mean the same bytes on a second open.
    size, digest = PIN["sources"][name]
    with (folder / name).open("rb") as source:
        data = source.read(size + 1)
    need(len(data) == size and hashlib.sha256(data).hexdigest() == digest,
         f"source changed before handoff: {name}")
    return data


def physical_image(folder, out):
    b = PIN["board"]
    ram_bytes = b["frames"] * b["page"]
    with out.open("w+b") as f:
        f.truncate(ram_bytes)  # sparse, previously zero RAM
        with mmap.mmap(f.fileno(), ram_bytes) as ram:
            bp, gdt, cmd = b["zeroPage"], b["gdt"], b["commandLineAt"]
            def w(fmt, where, *values):
                struct.pack_into("<" + fmt, ram, where, *values)
            kernel = memoryview(pinned_bytes(folder, "linux"))
            off, size = b["protectedFileOffset"], b["protectedBytes"]
            end = 0x202 + kernel[0x201]
            ram[bp+0x1f1:bp+end] = kernel[0x1f1:end]
            ram[b["entry"]:b["entry"]+size] = kernel[off:off+size]
            del kernel
            data = pinned_bytes(folder, "initrd.gz")
            rd = b["initrdAt"]
            ram[rd:rd+len(data)] = data
            command = PIN["commandLine"].encode("ascii") + b"\0"
            ram[cmd:cmd+len(command)] = command
            w("I",bp+0x208,0);w("B",bp+0x210,0xff);w("B",bp+0x211,1)
            w("III",bp+0x214,b["entry"],rd,len(data));w("I",bp+0x224,0);w("I",bp+0x228,cmd)
            w("Q",bp+0x240,0);w("Q",bp+0x250,0)
            w("B",bp+0x1e8,len(b["memoryMap"]))
            for i, row in enumerate(b["memoryMap"]):
                w("QQI",bp+0x2d0+i*20,*row)
            w("QQ",gdt+16,0x00cf9b000000ffff,0x00cf93000000ffff)


def printed(message):
    # Shell xtrace echoes the argument to echo before executing it. Only the
    # exact line written by the real command can count as a stage.
    return rb"(?m)^" + re.escape(message.encode()) + rb"\r*\n"


def result_lines(nonce):
    n, e = re.escape(nonce.encode()), PIN["expect"]
    argv = re.escape((" ".join(e["pid1Argv"])+" ").encode())
    return (
        rb"(?m)^PID\[" + n + rb"\]:" + argv + rb"\|(\d+)\|"
        + re.escape(PIN["kernelVersion"].encode()) + rb"\r*\n",
        printed("VAL[" + nonce + "]:" + str(e["childValue"])),
        printed("RC[" + nonce + "]:" + str(e["childStatus"])),
    )


def child_pid(match):
    pid = int(match.group(1))
    need(pid > 1, "second shell must be a real child, not PID1")
    return pid


def observe(folder, vm, output, seconds):
    proof = verify(folder)
    nonce = secrets.token_hex(9)
    wire = bytearray()
    board, uart = PIN["board"], PIN["board"]["uart"]
    args = [board["entry"],board["gdt"],board["zeroPage"],board["physicalBits"],uart["port"],uart["irq"],os.getpid()]
    with tempfile.TemporaryDirectory() as scratch, output.open("xb") as capture:
        seed = Path(scratch) / "ram"
        physical_image(folder, seed)
        start = time.monotonic()
        end = start + seconds
        # The one helper owns every fd/thread/vCPU. Reaping it retires the VM.
        process = subprocess.Popen([vm,seed,*map(hex,args)],stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE,stderr=subprocess.PIPE,bufsize=0)
        def tx(data):
            process.stdin.write(data);process.stdin.flush()
        cursor = 0
        times = {}
        with selectors.DefaultSelector() as sel:
            sel.register(process.stdout,selectors.EVENT_READ)
            def expect(pattern, phase):
                nonlocal cursor
                rx = re.compile(pattern)
                while True:
                    match = rx.search(wire,cursor)
                    if match:
                        cursor = match.end()
                        times[phase] = {"serialEnd":cursor,"hostSeconds":round(time.monotonic()-start,6)}
                        return match
                    remain = end-time.monotonic()
                    need(remain > 0 and sel.select(remain), f"KVM bound before {phase}")
                    block = os.read(process.stdout.fileno(),16384)
                    if not block:
                        raise RuntimeError("KVM stopped: "+process.stderr.read().decode(errors="replace"))
                    need(len(wire)+len(block)<=2*1024*1024,"serial diagnostic limit")
                    wire.extend(block)
                    capture.write(block)
            try:
                expect(rb"Linux version "+re.escape(PIN["kernelVersion"].encode())+rb" ", "kernel")
                expect(printed(PIN["expect"]["firstShell"]), "realInitFirstChild")
                # A command typed into the raw console before sh enables its tty
                # can be lost. Wait for the actual shell prompts, not just echo.
                expect(rb"(?:^|[\r\n])[^\r\n#]{0,32}# ", "firstPrompt")
                tx(b"exit\r")
                expect(printed(PIN["expect"]["secondShell"]), "mountedProcSecondChild")
                expect(rb"(?:^|[\r\n])[^\r\n#]{0,32}# ", "secondPrompt")
                # No literal completed result line is sent. stdout/stderr
                # share this real UART; only guest stdout can produce the
                # anchored expanded values used below.
                cmd = ("tag="+nonce+"; p=$(tr '\\000' ' ' </proc/1/cmdline); "
                       "printf '\\nPID[%s]:%s|%s|%s\\n' \"$tag\" \"$p\" \"$$\" \"$(uname -r)\"; "
                       "sh -c 'printf \"VAL[%s]:%d\\n\" \"$1\" \"$((17+20))\"; exit 37' sh \"$tag\"; "
                       "s=$?; printf 'RC[%s]:%s\\n' \"$tag\" \"$s\"\r").encode()
                tx(cmd)
                identity, value, status = result_lines(nonce)
                shell_pid = child_pid(expect(identity, "pid1AndShell"))
                expect(value, "childResult")
                expect(status, "childExit37")
            finally:
                if process.poll() is None: process.kill()
                process.wait(timeout=3)
                device_log = process.stderr.read().decode(errors="replace")
                process.stderr.close();process.stdin.close();process.stdout.close()
            need(uart["baud"] > 0 and 115200 % uart["baud"] == 0 and [uart["data"],uart["parity"],uart["stop"]] == [8,"none",1],
                 "unsupported reference wire format")
            config = f"UART {uart['port']:x} {uart['irq']} {115200//uart['baud']} 3"
            need(device_log.splitlines().count(config)==1,"guest did not set the declared serial divisor/8N1 on a transmitted byte")
    return {**proof,"engine":"hardware KVM (not Sods)","nonce":nonce,"shellPid":shell_pid,
            "childValue":PIN["expect"]["childValue"],"childExit":PIN["expect"]["childStatus"],
            "uart":uart,"stages":times,"wireSHA256":hashlib.sha256(wire).hexdigest(),
            "scope":"diskless installer initramfs; not installed Debian, systemd or engine acceptance"}


if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder",type=Path);cli.add_argument("kvm",type=Path);cli.add_argument("serial",type=Path)
    cli.add_argument("--timeout",type=int,default=45)
    a=cli.parse_args();need(1<=a.timeout<=90,"bounded 1..90 second reference")
    need(not a.serial.exists(),"use a new serial output path")
    print(json.dumps(observe(a.folder.resolve(),a.kvm.resolve(),a.serial,a.timeout),sort_keys=True))
