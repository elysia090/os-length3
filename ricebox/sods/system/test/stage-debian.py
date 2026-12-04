"""Stage a pinned stock kernel with real Debian dash, without copying a distro."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def exact(path, pin):
    data = path.read_bytes()
    if digest(data) != pin:
        raise ValueError(f"Input SHA-256 mismatch: {path}")
    return data


def make_initramfs(rootfs, pid1, tty, additions=()):
    archive = bytearray()
    count = 0

    def add(name, mode, data=b"", major=0, minor=0):
        nonlocal count
        count += 1
        name = name.encode() + b"\0"
        fields = (count, mode, 0, 0, 1, 0, len(data), 0, 0,
                  major, minor, len(name), 0)
        archive.extend(b"070701" + "".join(f"{x:08x}" for x in fields).encode())
        archive.extend(name)
        archive.extend(bytes(-len(archive) % 4))
        archive.extend(data)
        archive.extend(bytes(-len(archive) % 4))

    for directory in ("dev", "proc", "usr", "usr/bin", "lib", "lib64",
                      "lib/x86_64-linux-gnu", "etc"):
        add(directory, 0o40755)
    add("dev/console", 0o20600, major=5, minor=1)
    if tty:
        add("dev/ttyS0", 0o20600, major=4, minor=64)
    add("init", 0o100755, pid1)
    files = [
        ("etc/debian_version", "etc/debian_version",
         "dba3470eb84e6f4891a6ce11d6eb010af7ab6ee30544e8ccd1ad9fe5f1ff7ee3"),
        ("usr/bin/dash", "usr/bin/dash",
         "a6f559e00b69a4aa4d8cb607be18d9386c5aee55c509e2c075549dcf00e00fc7"),
        ("usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2",
         "lib64/ld-linux-x86-64.so.2",
         "c8438e4fde1934e61c88311633f00949ff645d5c04cdb8671fa3d78164d2f307"),
        ("usr/lib/x86_64-linux-gnu/libc.so.6", "lib/x86_64-linux-gnu/libc.so.6",
         "9792e3cbb541c8f44c7acf5f14f4022ea62998ecc787d326bed4d8b6547dfd92"),
    ]
    with tarfile.open(rootfs, "r:gz") as root:
        for name, guest, pin in files:
            with root.extractfile(name) as source:
                data = source.read()
            if digest(data) != pin:
                raise ValueError(f"Unexpected Debian member {name}")
            add(guest, 0o100755, data)
    for name, mode, data in additions:
        add(name, mode, data)
    add("TRAILER!!!", 0)
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kernel", type=Path)
    parser.add_argument("rootfs", type=Path)
    parser.add_argument("vm", type=Path)
    parser.add_argument("emitter", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--amd64-cc", default="cc")
    parser.add_argument("--vm-pin", default="234cec7f70edeb73cd68e3233e1ea05bec0890e47736b2951f606998b0fd3be0")
    parser.add_argument("--tty", action="store_true")
    args = parser.parse_args()

    kernel = exact(args.kernel, "14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed")
    vm = exact(args.vm, args.vm_pin)
    emitter = exact(args.emitter, "263e444dc64d0cd93a52a9413e1046e9379ae5ad8a7900c87129b8289849e565")
    with args.rootfs.open("rb") as root:
        if hashlib.file_digest(root, "sha256").hexdigest() != (
            "a1d156b0aab5fb07d822a7f4681f6d3ed1689073531c34f5668818c233633f11"
        ):
            raise ValueError("Unexpected Debian rootfs")

    out = args.out.resolve()
    sentinel = out / "host-witness-not-lent"
    if any(char.isspace() or char in '"\\' for char in str(sentinel)):
        raise ValueError("Use a fixture path without whitespace, quote or backslash")
    out.mkdir()
    with tempfile.TemporaryDirectory(dir=out) as work:
        pid1 = Path(work) / "pid1"
        flags = ["-DSODS_TEST_INTERACTIVE"] if args.tty else []
        subprocess.run([args.amd64_cc, "-static", "-O2", "-Wl,--build-id=none",
                        *flags, str(Path(__file__).with_name("debian-user.c")),
                        "-o", str(pid1)], check=True)
        data = pid1.read_bytes()
        if data[:6] != b"\x7fELF\x02\x01" or data[18:20] != b"\x3e\x00":
            raise ValueError("Test PID1 must be a static amd64 ELF")
        initramfs = make_initramfs(args.rootfs, data, args.tty)
    sentinel.write_text("This path is not part of the guest boot authority\n")

    objects = {"system": None}
    chunk_bytes = 65536
    for name, data in (("kernel", kernel), ("initramfs", initramfs),
                       ("vm", vm), ("compiler", emitter)):
        file = name + ".object"
        with (out / file).open("xb") as output:
            output.write(data)
        objects[name] = dict(file=file, bytes=len(data), sha256=digest(data),
                             chunkBytes=chunk_bytes, chunks=[
                                 digest(data[i:i + chunk_bytes])
                                 for i in range(0, len(data), chunk_bytes)])
    manifest = dict(format="linux-release-v1", cpu="x86-64-v2", ramBytes=536870912,
                    command="rdinit=/init console=ttyS0,115200 earlyprintk=serial "
                            "nokaslr noapic mitigations=off panic=-1 "
                            f"RICEBOX_HOST_SENTINEL={sentinel}", objects=objects)
    raw = (json.dumps(manifest, separators=(",", ":")) + "\n").encode()
    with (out / "release.json").open("xb") as output:
        output.write(raw)
    print(digest(raw))


if __name__ == "__main__":
    main()
