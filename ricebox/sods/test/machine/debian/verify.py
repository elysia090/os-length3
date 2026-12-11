#!/usr/bin/env python3
"""Verify the exact d-i source chain into a caller-owned directory; no execution."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import urllib.request

HERE = Path(__file__).resolve().parent
PIN = json.loads((HERE / "pin.json").read_bytes())


def need(ok, what):
    if not ok:
        raise ValueError(what)


def checked_file(path, size_digest):
    size, digest = size_digest
    need(path.is_file() and path.stat().st_size == size, f"missing or wrong length: {path}")
    with path.open("rb") as f:
        need(hashlib.file_digest(f, "sha256").hexdigest() == digest, f"SHA256 mismatch: {path}")


def sources():
    base, images = PIN["snapshot"], PIN["directory"]
    for name, (primary, size, digest) in PIN["keys"].items():
        yield name, (size, digest), f"https://ftp-master.debian.org/keys/{name}"
    for name, pair in PIN["sources"].items():
        tail = "InRelease" if name == "InRelease" else f"{images}/SHA256SUMS" if name == "SHA256SUMS" else f"{images}/netboot/debian-installer/amd64/{name}"
        yield name, pair, f"{base}/{tail}"


def acquire(folder, fetch):
    for name, pair, url in sources():
        dest = folder / name
        if fetch and not dest.exists():
            # No archive is unpacked. Never replace a possibly user-owned file,
            # trust a partial response or accept a file above the pinned length.
            with tempfile.NamedTemporaryFile(dir=folder) as tmp, urllib.request.urlopen(url, timeout=60) as src:
                total = 0
                while part := src.read(1 << 20):
                    total += len(part)
                    need(total <= pair[0], f"oversize {name}")
                    tmp.write(part)
                tmp.flush()
                checked_file(Path(tmp.name), pair)
                os.link(tmp.name, dest)
        else:
            checked_file(dest, pair)


def authenticated_path(folder):
    with tempfile.TemporaryDirectory() as private:
        home = Path(private)
        keyring = home / "public.gpg"
        subprocess.run(["gpg", "--no-options", "--batch", "--homedir", private, "--dearmor", "--output", keyring],
                       input=b"".join((folder / k).read_bytes() for k in PIN["keys"]), check=True, capture_output=True)
        release = home / "Release"
        result = subprocess.run(["gpgv", "--homedir", private, "--status-fd", "1", "--keyring", keyring,
                                 "--output", release, folder / "InRelease"], check=True, capture_output=True, text=True)
        primary = [line.split()[-1] for line in result.stdout.splitlines() if line.startswith("[GNUPG:] VALIDSIG ")]
        need(sorted(primary) == sorted(v[0] for v in PIN["keys"].values()), "signed release: required primary keys")
        lines = release.read_text().splitlines()
    need(all(lines.count(x) == 1 for x in ("Origin: Debian", "Codename: trixie", "Version: 13.8", "SHA256:")), "release identity")
    members = []
    for line in lines[lines.index("SHA256:") + 1:]:
        if not line.startswith(" "):
            break
        fields = line.split()
        if len(fields) == 3 and fields[2] == PIN["directory"] + "/SHA256SUMS":
            members.append((int(fields[1]), fields[0]))
    need(members == [tuple(PIN["sources"]["SHA256SUMS"])], "signed SHA256SUMS path/length/hash")
    sums = (folder / "SHA256SUMS").read_text().splitlines()
    for name in ("linux", "initrd.gz"):
        path = "./netboot/debian-installer/amd64/" + name
        values = [v.split()[0] for v in sums if len(v.split()) == 2 and v.split()[1] == path]
        need(values == [PIN["sources"][name][1]], "signed installer member: " + name)
    return sorted(primary)


def board_layout(b, command):
    # This board has one diskless, 32-bit protected entry on a 48-bit linear
    # machine. The full RAM extent (including the BIOS hole) is described.
    size = b["frames"] * b["page"]
    need(b["profile"] == "ram-uart-pc-v1" and b["vcpus"] == 1 and
         b["page"] == 4096 and 0x100000 < size <= 0x40000000 and
         36 <= b["physicalBits"] <= 52 and b["linearBits"] == 48, "reference board")
    need(b["memoryMap"] == [[0,0xa0000,1],[0xa0000,0x60000,2],[0x100000,size-0x100000,1]], "E820 map")
    regions = [(b["gdt"],32),(b["zeroPage"],4096),(b["commandLineAt"],len(command)+1)]
    low_end = 0
    for start, length in sorted(regions):
        need(0 < start and low_end <= start and start+length <= 0xa0000, "boot pointer placement")
        low_end = start+length
    tokens = command.split()
    need(not any(x.startswith((b"init=",b"rdinit=")) for x in tokens) and
         b"BOOT_DEBUG=3" in tokens and b"\0" not in command, "unmodified /init")
    need(b["uart"] == {"port":0x3f8,"irq":4,"baud":115200,"data":8,"parity":"none","stop":1},
         "independent COM1 wire")
    return size


def linux_setup(folder):
    b = PIN["board"]
    command = PIN["commandLine"].encode("ascii")
    ram = board_layout(b,command)
    with (folder / "linux").open("rb") as f:
        h = f.read(32768)
    u = lambda p, n: int.from_bytes(h[p:p+n], "little")
    need(h[0x202:0x206] == b"HdrS" and u(0x1fe, 2) == 0xaa55 and u(0x206,2) == 0x20f, "bzImage header")
    need((u(0x1f1, 1) + 1) * 512 == b["protectedFileOffset"] and u(0x1f4,4) * 16 == b["protectedBytes"], "protected extent")
    need(u(0x234, 1) and u(0x236,2) & 1 and u(0x258, 8) == b["entry"] and u(0x260,4) == b["workspace"], "kernel relocation/workspace")
    offset = u(0x20e,2) + 0x200
    need(h[offset:].split(b" ",1)[0].decode() == PIN["kernelVersion"], "kernel release")
    need(len(command)+1 <= u(0x238,4) and b["entry"] >= 0x100000 and
         b["workspace"] >= b["protectedBytes"] and
         b["protectedFileOffset"]+b["protectedBytes"] <= PIN["sources"]["linux"][0],"kernel/cmdline extent")
    size = PIN["sources"]["initrd.gz"][0]
    base = ((min(ram,u(0x22c,4)+1)-size)//b["page"])*b["page"]
    need(base == b["initrdAt"] and base >= b["entry"] + b["workspace"], "initramfs placement")


def verify_initramfs(folder):
    # No filesystem extraction. Stream authenticated newc records; retain only
    # these two upstream scripts used to pin the expectation of a real /init.
    required = PIN["initrdMembers"]
    seen = set()
    with gzip.open(folder / "initrd.gz", "rb") as z:
        while True:
            h = z.read(110)
            need(len(h) == 110 and h[:6] == b"070701", "newc record")
            fields = [int(h[6+i*8:14+i*8], 16) for i in range(13)]
            mode, size, namesize = fields[1], fields[6], fields[11]
            need(1 <= namesize <= 4096, "newc name")
            name = z.read(namesize)
            need(name.endswith(b"\0"), "newc name terminator")
            name = name[:-1].decode()
            z.read((-(110+namesize)) % 4)
            if name == "TRAILER!!!":
                break
            if name in required:
                m, n, d = required[name]
                need(name not in seen and mode == m and size == n, "initramfs member identity")
                need(hashlib.sha256(z.read(size)).hexdigest() == d, "initramfs content: "+name)
                seen.add(name)
            else:
                left = size
                while left:
                    chunk = z.read(min(left, 1 << 20))
                    need(chunk, "truncated newc contents")
                    left -= len(chunk)
            z.read((-size) % 4)
    need(seen == set(required), "missing actual initramfs entry or shell support")


def verify(folder, fetch=False):
    if fetch:
        folder.mkdir(parents=True, exist_ok=True)
    acquire(folder, fetch)
    signers = authenticated_path(folder)
    linux_setup(folder)
    verify_initramfs(folder)
    return {"suite":PIN["release"],"signers":signers,"kernel":PIN["sources"]["linux"][1],
            "initramfs":PIN["sources"]["initrd.gz"][1],"guestInit":PIN["initrdMembers"]["init"][2],
            "profileSHA256":hashlib.sha256((HERE/"pin.json").read_bytes()).hexdigest()}


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--fetch", action="store_true", help="explicitly fetch missing pinned files; default is offline")
    args = cli.parse_args()
    print(json.dumps(verify(args.folder.resolve(), args.fetch), sort_keys=True))
