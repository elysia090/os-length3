"""Boot just our image in a disposable PC; match only the post-firmware UART record."""
import os
import re
import secrets
import selectors
import shutil
import subprocess
import sys
import struct
import tempfile
import time
from pathlib import Path


def firmware():
    code, variables = os.getenv("OVMF_CODE"), os.getenv("OVMF_VARS")
    if code or variables:
        if not code or not variables:
            sys.exit("set OVMF_CODE and OVMF_VARS to a matching pair of raw firmware files")
        return Path(code), Path(variables)
    for base, name, var in (
        ("/usr/share/edk2/x64", "OVMF_CODE.4m.fd", "OVMF_VARS.4m.fd"),
        ("/usr/share/OVMF", "OVMF_CODE_4M.fd", "OVMF_VARS_4M.fd"),
        ("/usr/share/OVMF", "OVMF_CODE.fd", "OVMF_VARS.fd"),
    ):
        paths = Path(base) / name, Path(base) / var
        if all(p.is_file() for p in paths):
            return paths
    sys.exit("OVMF not found: set OVMF_CODE and OVMF_VARS")


def boot(image, with_media, *, source=None, rejected=False):
    code, var_template = firmware()
    receipt = re.compile(rb"ricebox: boot-services=off descriptors=0x([0-9a-f]{16}) "
                         rb"conventional-pages=0x([0-9a-f]{16}) owned-bytes=65536 ram-check=ok\r\n")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        efi = root / "esp" / "EFI" / "BOOT"
        efi.mkdir(parents=True)
        shutil.copyfile(image, efi / "BOOTX64.EFI")
        variables, log = root / "vars.fd", root / "qemu.log"
        shutil.copyfile(var_template, variables)
        qemu = os.getenv("QEMU", "qemu-system-x86_64")
        argv = [qemu, "-machine", "pc", "-accel", "tcg", "-m", os.getenv("VM_RAM_MB", "128"),
                "-nodefaults", "-display", "none", "-monitor", "none", "-nic", "none", "-no-reboot",
                "-serial", "stdio",
                "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
                "-drive", f"if=pflash,format=raw,unit=1,file={variables}",
                "-drive", f"if=ide,format=raw,file=fat:rw:{root / 'esp'}"]
        raw_media = root / "fixture.raw"
        # Compare complete file afterward as well as the interface's READ_ONLY result.
        fields = b"ricebox: storage=absent write=readonly\r\n"
        if with_media:
            if source is None:
                data = secrets.token_bytes(4096)
            else:
                frame = struct.pack("<I", len(source)) + source
                data = frame.ljust(max(4096, (len(frame) + 511) // 512 * 512), b"\x00")
            raw_media.write_bytes(data)
            h = 14695981039346656037
            for b in data[:512] + data[-512:]:
                h = ((h ^ b) * 1099511628211) & ((1 << 64) - 1)
            fields = f"ricebox: storage=ok end-sectors-fnv={h:016x} lba-end=range ram-end=range write=readonly\r\n".encode()
            argv.extend(["-drive", f"if=ide,index=2,format=raw,file={raw_media}"])
        if os.getenv("QEMU_DATA"):
            argv.extend(["-L", os.environ["QEMU_DATA"]])
        with log.open("wb") as out:
            proc = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=out,
                                    env={**os.environ, "TMPDIR": tmp}, bufsize=0)
            try:
                end = time.monotonic() + 30
                with selectors.DefaultSelector() as poll:
                    poll.register(proc.stdout, selectors.EVENT_READ)
                    raw = bytearray()
                    nonce = secrets.token_bytes(1)
                    sent = False
                    echo = f"ricebox: console-rx=0x{nonce[0]:016x}\r\n".encode()
                    while time.monotonic() < end and proc.poll() is None:
                        if not poll.select(0.1):
                            continue
                        chunk = os.read(proc.stdout.fileno(), 8192)
                        if not chunk:
                            break
                        raw.extend(chunk)
                        if b"ricebox: boot failed" in raw:
                            break
                        if b"ricebox: console-ready\r\n" in raw and not sent:
                            proc.stdin.write(nonce)
                            sent = True
                        if echo in raw:
                            match = receipt.search(raw)
                            if not match or not all(int(n,16) for n in match.groups()) or fields not in raw:
                                break
                            if with_media and raw_media.read_bytes() != data:
                                sys.exit("read-only evidence disk changed")
                            print(match.group(0).decode().strip())
                            print(fields.decode().strip())
                            print(echo.decode().strip())
                            if source is None:
                                return
                            label = b"ricebox: cozaic object\r\n"
                            error = b"ricebox: cozaic rejected source\r\n"
                            if rejected:
                                if error not in raw or label in raw:
                                    sys.exit("invalid C was not rejected")
                                return
                            at = raw.find(label)
                            if at < 0 or error in raw:
                                sys.exit("missing compiler object")
                            at += len(label)
                            n, = struct.unpack_from("<I", raw, at)
                            at += 4
                            if not n or not raw[at+n:].startswith(b"\r\nricebox: cozaic done\r\n"):
                                sys.exit("truncated compiler object")
                            return bytes(raw[at:at+n])
                    sys.exit(f"missing machine receipt: {bytes(raw[-2000:])!r}\n{log.read_text(errors='replace')[-1000:]}")
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()


if __name__ == "__main__":
    for media in (False, True):
        boot(Path(sys.argv[1]), media)
