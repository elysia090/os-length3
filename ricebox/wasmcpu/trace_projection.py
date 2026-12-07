"""Check a fresh RTL PC trace against the independent unoptimized trace."""

from pathlib import Path
from sys import argv


def compare(program, omitted, reference, rtl):
    wasm = Path(program).read_bytes()
    elided = set(Path(omitted).read_text().splitlines())
    for offset in elided:
        pc = int(offset, 16)
        if not 0 < pc < len(wasm) or wasm[pc] != 0x20:
            raise ValueError(f"elided offset 0x{pc:x} is not an original local.get")
    kept = skipped = 0
    with Path(reference).open() as model, Path(rtl).open() as machine:
        for expected in model:
            if expected.rstrip("\n") in elided:
                skipped += 1
                continue
            observed = next(machine, None)
            if expected != observed:
                raise ValueError(f"RTL PC {observed!r}, expected {expected!r} at retained row {kept}")
            kept += 1
        if next(machine, None) is not None:
            raise ValueError("RTL PC trace continues beyond the reference")
    print(f"Original PC records {kept + skipped:,}; kept {kept:,}; forwarded copies {skipped:,}")


if __name__ == "__main__":
    compare(*argv[1:])
