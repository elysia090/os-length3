"""Stage direct boot of unmodified Debian into a fresh ext4 test volume."""
import argparse
import hashlib
import json
from pathlib import Path
import secrets
import subprocess
import tempfile

MODULES = {
    "crc16": "d8340c9dcf0f8d464bca4dd1d058a904130a4e29aa8ebaf01d5cfc194e328b2b",
    "crc32c_generic": "d53eb6745d0581880788a5933daaae8ac74e07a7d664546555c50810dd649d63",
    "ext4": "9631e2f342929a407ee3d561827689822f242427e27717eee82e6747c42b5625",
    "jbd2": "5074e359b363d243903a3a54df950ee8556f5c7f5790408c2550ab5ad2382f11",
    "mbcache": "1ee0fabfb3058995635c6cdc45b459a78bce5930289a763e70cef523351bff1e",
    "virtio_blk": "221b3f4f2c3bd513122527a5b6c3a81462fcbb5a179a07d47cb068b416c819b2",
    "virtio_mmio": "536e20189f832cd6b5f2a77cbbbce8a516828580bd6acf7602daa3934641543b",
}
KERNEL = "14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed"
EMITTER = "263e444dc64d0cd93a52a9413e1046e9379ae5ad8a7900c87129b8289849e565"
VOLUME_BYTES = 16 * 1024 * 1024
CHUNK_BYTES = 64 * 1024


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read_exact(file, pin):
    data = file.read_bytes()
    if sha(data) != pin:
        raise ValueError(f"Input SHA-256 mismatch: {file}")
    return data


def initramfs(pid1, modules):
    out = bytearray()
    sequence = 0

    def entry(name, mode, data=b"", major=0, minor=0):
        nonlocal sequence
        sequence += 1
        name = name.encode() + b"\0"
        fields = (sequence, mode, 0, 0, 1, 0, len(data), 0, 0, major, minor, len(name), 0)
        out.extend(b"070701" + "".join(f"{x:08x}" for x in fields).encode())
        out.extend(name)
        out.extend(bytes(-len(out) % 4))
        out.extend(data)
        out.extend(bytes(-len(out) % 4))

    for path in ("dev", "proc", "disk", "mod"):
        entry(path, 0o40755)
    entry("dev/console", 0o20600, major=5, minor=1)
    entry("init", 0o100755, pid1)
    for name, data in modules.items():
        entry(f"mod/{name}.ko", 0o100644, data)
    entry("TRAILER!!!", 0)
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("kernel", "vm", "emitter", "modules", "out"):
        p.add_argument(name, type=Path)
    p.add_argument("--vm-pin", required=True)
    p.add_argument("--amd64-cc", default="cc")
    p.add_argument("--mke2fs", default="mke2fs")
    a = p.parse_args()

    sources = {"kernel": read_exact(a.kernel, KERNEL), "vm": read_exact(a.vm, a.vm_pin),
               "compiler": read_exact(a.emitter, EMITTER)}
    modules = {name: read_exact(a.modules / f"{name}.ko", digest)
               for name, digest in MODULES.items()}
    with tempfile.TemporaryDirectory(dir=a.out.parent) as temporary:
        binary = Path(temporary) / "pid1"
        subprocess.run([a.amd64_cc, "-static", "-O2", "-Wl,--build-id=none", "-Werror",
                        "-Wall", "-Wextra", str(Path(__file__).with_name("disk-init.c")),
                        "-o", binary], check=True)
        pid1 = binary.read_bytes()
        if pid1[:6] != b"\x7fELF\x02\x01" or pid1[18:20] != b"\x3e\x00":
            raise ValueError("Test PID 1 must be an amd64 ELF")
    sources["initramfs"] = initramfs(pid1, modules)

    a.out.mkdir()
    seed = a.out / "seed.ext4"
    with seed.open("xb") as f:
        f.truncate(VOLUME_BYTES)
    subprocess.run([a.mke2fs, "-q", "-F", "-t", "ext4", "-b", "4096",
                    "-E", "lazy_itable_init=0,lazy_journal_init=0", seed], check=True)
    objects = {"system": None}
    for name, data in sources.items():
        file = f"{name}.object"
        (a.out / file).write_bytes(data)
        objects[name] = dict(file=file, bytes=len(data), sha256=sha(data),
                             chunkBytes=CHUNK_BYTES, chunks=[
                                 sha(data[i:i + CHUNK_BYTES]) for i in range(0, len(data), CHUNK_BYTES)
                             ])
    token = secrets.token_hex(16)
    for phase in ("write", "read"):
        command = ("rdinit=/init console=ttyS0,115200 earlyprintk=serial nokaslr "
                   "noapic mitigations=off panic=-1 "
                   f"RICEBOX_DISK_PHASE={phase} RICEBOX_DISK_EXPECT={token}")
        data = (json.dumps(dict(format="linux-release-v1", cpu="x86-64-v2",
                                ramBytes=536870912, command=command, objects=objects),
                           separators=(",", ":")) + "\n").encode()
        directory = a.out / phase
        directory.mkdir()
        (directory / "release.json").write_bytes(data)
        (directory / "pin").write_text(sha(data) + "\n")


if __name__ == "__main__":
    main()
