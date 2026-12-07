"""Build the unmodified Debian fixture for the real system Prompt entry."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile

KERNEL = "14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed"
ROOTFS = "a1d156b0aab5fb07d822a7f4681f6d3ed1689073531c34f5668818c233633f11"
EMITTER = "263e444dc64d0cd93a52a9413e1046e9379ae5ad8a7900c87129b8289849e565"


def digest(blob):
    return hashlib.sha256(blob).hexdigest()


def read_exact(path, pin):
    data = path.read_bytes()
    if digest(data) != pin:
        raise ValueError(f"Input SHA-256 mismatch: {path}")
    return data


def build_amd64(cc, source, destination):
    subprocess.run([cc, "-static", "-O2", "-Wl,--build-id=none",
                    "-Wall", "-Wextra", "-Werror", source, "-o", destination], check=True)
    binary = destination.read_bytes()
    if binary[:6] != b"\x7fELF\x02\x01" or binary[18:20] != b"\x3e\x00":
        raise ValueError(f"Expected an amd64 ELF: {source}")
    return binary


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("kernel", "rootfs", "vm", "emitter", "out"):
        p.add_argument(name, type=Path)
    p.add_argument("--vm-pin", required=True)
    p.add_argument("--amd64-cc", default="cc")
    p.add_argument("--workspace-modules", type=Path,
                   help="include the pinned Debian virtio/ext4 modules for a required workspace")
    p.add_argument("--workspace-durability", action="store_true",
                   help="include the acceptance-only fsync/read command")
    a = p.parse_args()
    if a.workspace_durability and not a.workspace_modules:
        p.error("--workspace-durability requires --workspace-modules")
    ricebox = Path(__file__).resolve().parents[2]
    system_test = ricebox / "sods/system/test"
    make_initramfs = runpy.run_path(str(system_test / "stage-debian.py"))["make_initramfs"]
    extra_paths = []
    setup = ""
    if a.workspace_modules:
        pins = runpy.run_path(str(system_test / "volume/stage.py"))["MODULES"]
        names = ("virtio_mmio", "virtio_blk", "crc16", "jbd2", "mbcache", "crc32c_generic", "ext4")
        extra_paths += [(folder, 0o40755, b"") for folder in ("work", "mod")]
        setup = "--prompt-workspace "
        for name in names:
            guest = f"mod/{name}.ko"
            extra_paths.append((guest, 0o100644, read_exact(a.workspace_modules / f"{name}.ko", pins[name])))
            setup += f"--prompt-module=/{guest} "
    with a.rootfs.open("rb") as rootfs:
        if hashlib.file_digest(rootfs, "sha256").hexdigest() != ROOTFS:
            raise ValueError("Unexpected stock Debian rootfs")
    objects = {
        "kernel": read_exact(a.kernel, KERNEL),
        "vm": read_exact(a.vm, a.vm_pin),
        "compiler": read_exact(a.emitter, EMITTER),
    }
    with tempfile.TemporaryDirectory(dir=a.out.parent) as temp:
        binary = build_amd64(a.amd64_cc, ricebox / "prompt/guest/init.c", Path(temp) / "init")
        if a.workspace_durability:
            helper = build_amd64(a.amd64_cc, Path(__file__).with_name("workspace-durability.c"),
                                 Path(temp) / "workspace-durability")
            extra_paths.append(("usr/bin/ricebox-workspace-durability", 0o100755, helper))
        objects["initramfs"] = make_initramfs(a.rootfs, binary, False, extra_paths)

    a.out.mkdir()
    descriptors = {"system": None}
    for name in ("kernel", "initramfs", "vm", "compiler"):
        blob = objects[name]
        file = name + ".object"
        (a.out / file).write_bytes(blob)
        descriptors[name] = dict(file=file, bytes=len(blob), sha256=digest(blob),
                                 chunkBytes=65536, chunks=[
                                     digest(blob[i:i + 65536]) for i in range(0, len(blob), 65536)
                                 ])
    command = ("rdinit=/init console=ttyS0,115200 earlyprintk=serial nokaslr noapic "
               "mitigations=off panic=-1 -- " + setup + "--prompt-argv /usr/bin/dash -i")
    raw = (json.dumps(dict(format="linux-release-v1", cpu="x86-64-v2",
                           ramBytes=536870912, command=command, objects=descriptors),
                      separators=(",", ":")) + "\n").encode()
    (a.out / "release.json").write_bytes(raw)
    print(digest(raw))


if __name__ == "__main__":
    main()
