"""Verify the exact control, allowing regenerated, nonsemantic timing fields."""
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def sha(data):
    return hashlib.sha256(data).hexdigest()


def semantic_descriptor(desc):
    return json.dumps(
        {key: desc[key] for key in ("elf", "wasm", "segments")},
        sort_keys=True, separators=(",", ":"),
    ).encode("utf-8")


def check(baseline):
    contract = json.loads((HERE / "fixture.json").read_bytes())
    for name, expected in contract["fileSha256"].items():
        if sha((baseline / name).read_bytes()) != expected:
            raise ValueError("not the recorded fixture: " + name)
    # pins.js must only be a JSON object wrapped as the expected ES module.
    program_pins = (baseline / "pins.js").read_text().strip()
    header = "export const pins = "
    if not program_pins.startswith(header) or not program_pins.endswith(";"):
        raise ValueError("unexpected fixture pin format")
    actual = json.loads(program_pins[len(header):-1])
    expected = {
        "peer.fragments.json": contract["fileSha256"]["assets/peer.fragments.json"],
        "x87.wasm": contract["fileSha256"]["assets/x87.wasm"],
        "peer.c": contract["fileSha256"]["assets/peer.c"],
        "bulk-unshared.wasm": contract["fileSha256"]["bulk-unshared.wasm"],
    }
    for program, digest in contract["programDescriptorSha256"].items():
        filename = program + ".json"
        raw = (baseline / "assets" / filename).read_bytes()
        if sha(semantic_descriptor(json.loads(raw))) != digest:
            raise ValueError("wrong prepare descriptor: " + filename)
        expected[filename] = sha(raw)
    if actual != expected:
        raise ValueError("pins do not bind the checked fixture")
    print("Pinned worker, loader, closure, ELF identities, modules and segments match")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
