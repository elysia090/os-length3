"""Boot just our image in a disposable PC; match only the post-firmware UART record."""
import os
import re
import shutil
import subprocess
import sys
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


def boot(image):
    code, var_template = firmware()
    receipt = re.compile(rb"ricebox: boot-services=off descriptors=0x([0-9a-f]{16}) "
                         rb"conventional-pages=0x([0-9a-f]{16}) owned-bytes=65536 ram-check=ok\r\n")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        efi = root / "esp" / "EFI" / "BOOT"
        efi.mkdir(parents=True)
        shutil.copyfile(image, efi / "BOOTX64.EFI")
        variables, serial, log = root / "vars.fd", root / "uart.log", root / "qemu.log"
        shutil.copyfile(var_template, variables)
        qemu = os.getenv("QEMU", "qemu-system-x86_64")
        argv = [qemu, "-machine", "pc", "-accel", "tcg", "-m", os.getenv("VM_RAM_MB", "128"),
                "-nodefaults", "-display", "none", "-monitor", "none", "-nic", "none", "-no-reboot",
                "-serial", f"file:{serial}",
                "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
                "-drive", f"if=pflash,format=raw,unit=1,file={variables}",
                "-drive", f"if=ide,format=raw,file=fat:rw:{root / 'esp'}"]
        if os.getenv("QEMU_DATA"):
            argv.extend(["-L", os.environ["QEMU_DATA"]])
        with log.open("wb") as out:
            proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=out, stderr=out, env={**os.environ, "TMPDIR": tmp})
            try:
                end = time.monotonic() + 30
                while True:
                    raw = serial.read_bytes() if serial.exists() else b""
                    match = receipt.search(raw)
                    if match and all(int(n, 16) > 0 for n in match.groups()):
                        print(match.group(0).decode().strip())
                        return
                    if proc.poll() is not None or time.monotonic() >= end or b"ricebox: boot failed" in raw:
                        sys.exit(f"no post-exit RAM receipt:\n{raw[-3000:]!r}\n{log.read_text(errors='replace')[-1000:]}")
                    time.sleep(0.05)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()


if __name__ == "__main__":
    boot(Path(sys.argv[1]))
