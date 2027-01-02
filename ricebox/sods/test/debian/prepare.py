"""Build the read-only root image once from the authenticated installer archive."""

import argparse
import hashlib
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path

from verify import ROOT, checked_file, direct_profile, need, pinned_bytes, verify


def prepare(inputs, vmlinux, output, mib):
    start = time.monotonic()
    verify(inputs)
    kernel = vmlinux.read_bytes()
    need(kernel[:7] == b"\x7fELF\x02\x01\x01" and b"Linux version 6.12.117 " in kernel, "expected vmlinux 6.12.117")
    need(not output.exists(), "use a fresh output directory")
    with tempfile.TemporaryDirectory(dir=output.parent) as work:
        stage = Path(work) / "boot"
        stage.mkdir()
        # Archive to archive. No guest-supplied path, symlink or device is
        # created on the host. Feed exactly the bytes covered by the pin.
        archive = Path(work) / "root.tar"
        subprocess.run(["bsdtar", "-cf", archive, "--format=ustar", "@-"],
                       input=pinned_bytes(inputs, "initrd.gz"), check=True)
        root = stage / "rootfs.img"
        subprocess.run(["mkfs.erofs", "-d0", "-b4096", "--tar=f", "-T0",
                        "-U", "00000000-0000-4000-8000-000000000001", "-E", "noinline_data",
                        root, archive], check=True, stdout=subprocess.DEVNULL)
        checked_file(root, ROOT)
        (stage / "vmlinux").write_bytes(kernel)
        profile = direct_profile([len(kernel), hashlib.sha256(kernel).hexdigest()], mib)
        (stage / "boot.json").write_text(json.dumps(profile, indent=2) + "\n")
        os.rename(stage, output)
    return {**profile, "prepareSeconds": round(time.monotonic() - start, 6)}


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("inputs", type=Path)
    cli.add_argument("vmlinux", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--ram", type=int, choices=(64, 128), default=64, help="usable RAM in MiB")
    args = cli.parse_args()
    print(json.dumps(prepare(args.inputs, args.vmlinux, args.output, args.ram), sort_keys=True))
