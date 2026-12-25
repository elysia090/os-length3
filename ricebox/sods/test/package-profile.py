"""Independent inputs for Ricebox 0.0.1. No network, old translator or generated Wasm."""
import argparse
import collections
import hashlib
import json
import os
import platform
import secrets
import struct
import subprocess
import tempfile
from pathlib import Path

INDEX = "91679c5f804ff1eae51bf449e1a8768890107282cd00bd853edbb8c5ec6ba1b3"
ROOT = "4b55026ff8bda221e8921f88075524c0679e305166ab445f17dcab62794f4f6b"
# The SHA of the entire compressed pack and of its *decompressed* main
# executable are distinct checks. A pack name is not its whole-file SHA.
RECEIPTS = {
    "busybox": ("31ed60195bb25753307367a4829fb64e939ae12c05e7c28b8c2450de321633c6",
                "5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63"),
    "bash": ("0ebefff66737908b08a930f5ccd64672c6c8f8e684cf23786fcb21eaf9290dfe",
             "b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f"),
}


def require(test, message):
    if not test:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


PLAIN = {**{name: plain for name, (_, plain) in RECEIPTS.items()},
         "passwd": "5c9c1e08e165816c0bdf4506b586c4012e831b86855e0589e09f08a5998edec7"}
GRANTS = "49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23"


def unpacked(guest):
    """The same files and grants, already taken out of the published packs."""
    output = {name: (guest / name).read_bytes() for name in PLAIN}
    for name, plain in PLAIN.items():
        require(digest(output[name]) == plain, f"{name}: release identity")
    grants = json.loads((guest / "grants.json").read_text())
    require(digest(json.dumps(grants, separators=(",", ":")).encode()) == GRANTS, "grants: release identity")
    return {"grants": grants}, output


def inputs(guest):
    if (guest / "grants.json").exists():
        return unpacked(guest)
    content = (guest / f"index-{INDEX}.json").read_bytes()
    require(digest(content) == INDEX, "unexpected release index")
    index = json.loads(content)
    require(index["sha256"] == ROOT and index["codec"] == "zstd", "unexpected root or codec")
    entries = {row["path"]: row for row in index["files"]}
    output = {}
    for name, (packed, plain) in {**RECEIPTS, "passwd": (
            "a2f5384935ca2ba151c110fe1b50944f027886e223278c566954383d2e55b132", PLAIN["passwd"])}.items():
        row = entries["/etc/passwd" if name == "passwd" else "/usr/bin/" + name]
        pack = index["packs"][row["pack"]]
        raw = (guest / "packs" / pack["name"]).read_bytes()
        require(len(raw) == pack["bytes"] and digest(raw) == packed, f"{name}: pack identity")
        start, size = row["at"], row["len"]
        require(0 <= start and 0 < size <= len(raw) - start, f"{name}: compressed extent")
        data = subprocess.run(["zstd", "-qdc"], input=raw[start:start+size],
                              capture_output=True, check=True, timeout=5).stdout
        require(len(data) == row["size"] and digest(data) == plain, f"{name}: release identity")
        print(f"{name}: {len(data)} original bytes, SHA256 {plain}")
        output[name] = data
    return index, output


def inventory(index, expanded):
    """Read only the headers of regular payloads with any execute bit."""
    counts = collections.Counter()
    for row in index["files"]:
        if not row["mode"] & 0o111:
            continue
        file = expanded / row["path"].lstrip("/")
        require(file.stat().st_size == row["size"], f"{row['path']}: expanded size")
        with file.open("rb") as f:
            header = f.read(64)
            if not header.startswith(b"\x7fELF"):
                counts["script" if header.startswith(b"#!") else "other"] += 1
                continue
            ident, kind, machine, _, _, phoff, _, _, _, entsize, nph, *_ = struct.unpack(
                "<16sHHIQQQIHHHHHH", header)
            require(ident[4:6] == b"\x02\x01" and kind == 3 and machine == 62 and entsize == 56,
                    f"{row['path']}: expected AMD64 little-endian ELF64 ET_DYN")
            f.seek(phoff)
            headers = list(struct.iter_unpack("<IIQQQQQQ", f.read(nph * entsize)))
            require(len(headers) == nph, f"{row['path']}: truncated program headers")
            require(not any(h[0] == 3 for h in headers), f"{row['path']}: unexpected PT_INTERP")
            dynamic = [h for h in headers if h[0] == 2]
            require(len(dynamic) == 1, f"{row['path']}: expected one PT_DYNAMIC")
            f.seek(dynamic[0][2])
            tags = dict(struct.iter_unpack("<qQ", f.read(dynamic[0][5])))
            require(tags.get(0x6ffffffb, 0) & 0x08000000 and 1 not in tags,
                    f"{row['path']}: expected DF_1_PIE and no DT_NEEDED")
            counts["AMD64 static PIE"] += 1
            counts["with PT_TLS"] += any(h[0] == 7 for h in headers)
            counts["above 1 MiB"] += row["size"] > 1 << 20
            counts["with DT_RELA"] += 7 in tags
            counts["with DT_RELR"] += 36 in tags
    expected = {"AMD64 static PIE": 284, "script": 68, "other": 10, "with PT_TLS": 43,
                "above 1 MiB": 216, "with DT_RELA": 283, "with DT_RELR": 0}
    require(counts == expected, f"release inventory differs: {dict(counts)}")
    print("executable-marked regular files (not symlink aliases):", dict(counts))


def native(files):
    require(platform.system() == "Linux" and platform.machine() == "x86_64",
            "the independent oracle needs native Linux/x86-64")
    nonce = secrets.token_hex(12)
    out, err = (nonce+"\npost:"+nonce+"\n").encode(), ("err:" + nonce + "\n").encode()
    script = """printf '%s\\n' "$1"; printf 'err:%s\\n' "$1" >&2; printf 'post:%s\\n' "$1"; exit 37"""
    cases = [("busybox", ["true"], b"", b"", 0),
             ("busybox", ["sh", "-c", script, "sods", nonce], out, err, 37),
             ("bash", ["--noprofile", "--norc", "-c", script, "sods", nonce], out, err, 37)]
    with tempfile.TemporaryDirectory() as d:
        for name in RECEIPTS:
            data = files[name]
            path = Path(d) / name
            path.write_bytes(data)
            path.chmod(0o700)
        for name, args, stdout, stderr, status in cases:
            result = subprocess.run([str(Path(d)/name), *args], cwd=d, env={}, capture_output=True,
                                    start_new_session=True, stdin=subprocess.DEVNULL, timeout=3)
            require((result.stdout, result.stderr, result.returncode) == (stdout, stderr, status),
                    f"{name} {args[:2]}: native output or exit mismatch")
            print(f"Linux: {name} {args[:2]}: stdout={len(stdout)}, stderr={len(stderr)}, exit={status}")


def shell_grants(index, files):
    if "grants" in index:
        return index["grants"]
    dirs = {r["path"]: r for r in index["dirs"]}
    rows = {r["path"]: r for r in index["files"]}
    children = sorted(p for p in dirs if p.startswith("/usr/") and p.count("/") == 2)
    # A complete directory assertion is earned, not inferred from the requested names.
    require(not any(r["path"].startswith("/usr/") and r["path"].count("/") == 2
                    for r in index["files"] + index["links"]), "unexpected /usr child outside directories")
    shell, passwd = rows["/usr/bin/bash"], rows["/etc/passwd"]
    return [dict(dirs["/usr"], complete=True), *(dirs[p] for p in children),
            {"path": shell["path"], "mode": shell["mode"], "size": shell["size"]},
            dirs["/etc"], {"path": passwd["path"], "mode": passwd["mode"], "bytes": list(files["passwd"])}]


def namespace_witness(index, files, compiler, drivers):
    script = drivers / "package-namespace.mjs"
    manifest = json.dumps(shell_grants(index, files), separators=(",", ":"))
    out = subprocess.run(["node", str(script), str(compiler.resolve(strict=True))],
                         input=manifest, capture_output=True, text=True, timeout=15)
    require(out.returncode == 0, "namespace: " + out.stderr)
    receipt = json.loads(out.stdout)
    require(receipt == {"namespace": "/etc/passwd", "sha256": digest(files["passwd"]),
            "mode": "0100644", "bytes": 74, "linux": 37, "wasm": [37, 37],
            "closedMissing": -2, "partial": "unsupported", "noGrant": "unsupported",
            "compiler": digest(compiler.read_bytes())}, "incomplete namespace witness")
    print(out.stdout.strip())


def sods_shell(name, index, files, wasm, chromium, scripts):
    """One actual original, one fresh nonce, and one native/portable receipt."""
    wasm = wasm.resolve(strict=True)
    grants = shell_grants(index, files) if name == "bash" else []
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory); root = base / "guest"
        for d in ("dev", "usr", "usr/bin"):
            (root / d).mkdir(parents=True, exist_ok=True)
        (root / "dev/tty").touch()
        for row in grants:
            out = root / row["path"].lstrip("/")
            if "bytes" in row:
                out.write_bytes(bytes(row["bytes"])); out.chmod(row["mode"])
            elif "size" not in row:
                out.mkdir(exist_ok=True); out.chmod(row["mode"])
        binary = root / "usr/bin" / name
        binary.write_bytes(files[name]); binary.chmod(0o755)
        manifest = base / "grants.json"
        encoded = json.dumps(grants, separators=(",", ":")).encode()
        manifest.write_bytes(encoded)
        nonce = secrets.token_hex(12)
        env = {**os.environ, "SODS_WASM": str(wasm)}
        if chromium:
            env["CHROMIUM"] = chromium
            command = ["node", str(scripts / "browser-worker.test.mjs"), "--package-shell", str(binary), nonce, str(manifest)]
        else:
            command = ["node", str(scripts / "package-shell.mjs"), str(binary), str(wasm), nonce, str(manifest)]
        stdout = subprocess.run(command, env=env, check=True, timeout=30,
                                stdout=subprocess.PIPE, text=True).stdout
        receipt = json.loads(stdout)
        expected = {"nonce": nonce, name: RECEIPTS[name][1], "compiler": digest(wasm.read_bytes()),
                    "grants": digest(encoded), "linux": 37, "node": 37, "stdout": 55, "stderr": 29,
                    "channels": [[1, 25], [2, 29], [1, 30]]}
        if chromium:
            expected["chromium"] = 37
        require(isinstance(receipt, dict) and all(receipt.get(k) == v for k, v in expected.items()),
                "missing or incorrect receipt for this guest, compiler, grants, and invocation")
        print(stdout.strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("guest", type=Path, help="Ricebox/payload/guest with its published index and packs")
    parser.add_argument("--expanded-root", type=Path, help="optional unpacked tree for the ELF header census")
    parser.add_argument("--native", action="store_true", help="run the two digest-checked original tools")
    parser.add_argument("--sods-wasm", type=Path, help="run the selected packaged shells on native Linux and Node Wasm")
    parser.add_argument("--shell", choices=["busybox","bash"], help="select one; default is both")
    parser.add_argument("--chromium", nargs="?", const="chromium", help="also run that witness in an isolated Chromium Worker")
    parser.add_argument("--namespace-wasm", type=Path, help="check the original guest passwd bytes and stat on Linux and two isolated Sods processes")
    parser.add_argument("--timing-inputs", type=Path, metavar="NEW_DIR",
                        help="export the pinned Bash ELF and its granted namespace for A/B replay")
    parser.add_argument("--runtime-drivers", action="store_true", help="run the runtime-specific namespace, shell and Worker fixtures")
    args = parser.parse_args()
    drivers = Path(__file__).resolve().parent
    if args.runtime_drivers:
        drivers = drivers / "runtime"
    if args.chromium and not args.sods_wasm:
        parser.error("--chromium requires --sods-wasm")
    index, files = inputs(args.guest)
    if args.timing_inputs:
        args.timing_inputs.mkdir()  # never replace an existing directory
        bash = args.timing_inputs / "bash"
        bash.write_bytes(files["bash"])
        bash.chmod(0o700)  # the timing runner also invokes the native Linux oracle
        grants = json.dumps(shell_grants(index, files), separators=(",", ":")).encode()
        (args.timing_inputs / "files.json").write_bytes(grants)
    if args.namespace_wasm:
        namespace_witness(index, files, args.namespace_wasm, drivers)
    if args.expanded_root:
        inventory(index, args.expanded_root)
    if args.native:
        native(files)
    if args.sods_wasm:
        for name in ([args.shell] if args.shell else RECEIPTS):
            sods_shell(name, index, files, args.sods_wasm, args.chromium, drivers)
