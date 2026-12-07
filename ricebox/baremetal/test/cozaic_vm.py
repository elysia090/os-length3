"""Only code generated from these known internal test sources is linked/run on the test host."""
import hashlib
import os
import secrets
import subprocess
import sys
import tempfile
from pathlib import Path

from boot_vm import boot

FIXED = b"int main(void) { volatile unsigned v = 0x1234u; return (v >> 4) == 0x123u ? 37 : 99; }\n"
ORACLE = "82c256f5c9a709856a44529af366b2e3d344f30373fe3007db5f95d34cf5fbbe"


def check(image, source, status, pinned=False):
    elf = boot(image, True, source=source)
    digest = hashlib.sha256(elf).hexdigest()
    if pinned and (len(elf) != 880 or digest != ORACLE):
        sys.exit(f"wrong object for published Wasm oracle: {len(elf)} bytes, {digest}")
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        obj = d / "boot-produced.o"
        obj.write_bytes(elf)
        if os.getenv("COZAIC_WASM"):
            src, ref = d / "input.c", d / "reference.o"
            src.write_bytes(source)
            subprocess.run(["node", str(Path(__file__).with_name("cozaic_reference.mjs")),
                            os.environ["COZAIC_WASM"], src, ref], check=True)
            if ref.read_bytes() != elf:
                sys.exit("freestanding compiler disagrees with reference Wasm")
        exe = d / "test"
        subprocess.run([os.getenv("HOST_CC", "cc"), "-no-pie", obj, "-o", exe], check=True)
        ret = subprocess.run([exe]).returncode
        if ret != status:
            sys.exit(f"linked guest-produced object returned {ret}, expected {status}")
    print(f"firmware-free Cozaic: {len(elf)} ELF bytes sha256={digest}; link/run exit={status}")


if __name__ == "__main__":
    image = Path(sys.argv[1])
    check(image, FIXED, 37, pinned=True)
    # Cross a sector boundary and vary source after the image has been linked.
    n = 10 + secrets.randbelow(200)
    source = ("/*" + "a" * 513 + f"*/\nint main(void) {{ return {n}; }}\n").encode()
    check(image, source, n)
    boot(image, True, source=b"int main( {", rejected=True)
    print("invalid source: guest compiler rejected; no object")
