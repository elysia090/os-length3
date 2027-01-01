"""Compile random programs with Cozaic and a reference compiler and compare
what they print.

    python3 compare.py --cozaic PATH [--cc cc] [--first N] [--count N] [--keep DIR]
        [--generator loops.py] [--mixed]

A mixed run also lets each compiler call what the other compiled.
"""
import argparse
import concurrent.futures
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).parent

REFERENCE = ["-w", "-fwrapv", "-fno-strict-aliasing", "-ffp-contract=off"]


def run(command, limit=20):
    return subprocess.run(command, capture_output=True, text=True, timeout=limit)


def check(seed, options, directory):
    base = pathlib.Path(directory) / str(seed)
    source = base.with_suffix(".c")
    source.write_text(run([sys.executable, HERE / options.generator, str(seed)]).stdout)
    # The two levels of the reference expose a program that is not portable.
    outputs = []
    for level in ("O0", "O1"):
        built = run([options.cc, *REFERENCE, "-" + level, source, "-o", base.with_suffix("." + level)])
        if built.returncode:
            return seed, "invalid", built.stderr
        try:
            outputs.append(run([base.with_suffix("." + level)], 5))
        except subprocess.TimeoutExpired:
            return seed, "slow", ""
    if outputs[0].stdout != outputs[1].stdout or outputs[0].returncode or outputs[1].returncode:
        return seed, "unportable", ""
    ours = [options.cozaic, "--target=x86_64-linux-musl"]
    theirs = [options.cc, *REFERENCE, "-std=c17"]
    ways = {"alone": [(ours, [])]}
    if options.mixed:
        ways["calling"] = [(ours, ["-DCALLER"]), (theirs, ["-DCALLEE"])]
        ways["called"] = [(theirs, ["-DCALLER"]), (ours, ["-DCALLEE"])]
    for way, parts in ways.items():
        objects = []
        for number, (compiler, side) in enumerate(parts):
            objects.append(base.with_suffix(f".{way}{number}.o"))
            built = run([*compiler, *side, "-c", source, "-o", objects[-1]])
            if built.returncode:
                return seed, "rejected", built.stderr
        built = run([options.cc, *objects, "-o", base.with_suffix(".exe")])
        if built.returncode:
            return seed, "unlinkable", built.stderr
        try:
            result = run([base.with_suffix(".exe")], 20)
        except subprocess.TimeoutExpired:
            return seed, "endless", ""
        if result.returncode or result.stdout != outputs[0].stdout:
            return seed, "different", f"{way}: exit {result.returncode}\n"
    for file in base.parent.glob(f"{seed}.*"):
        file.unlink()
    return seed, "same", ""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cozaic", required=True)
    parser.add_argument("--cc", default="cc")
    parser.add_argument("--first", type=int, default=1)
    parser.add_argument("--count", type=int, default=200)
    parser.add_argument("--keep", help="keep the files of every program that fails here")
    parser.add_argument("--generator", default="generate.py")
    parser.add_argument("--mixed", action="store_true")
    options = parser.parse_args()
    tally, failed = {}, 0
    with tempfile.TemporaryDirectory() as temporary:
        directory = options.keep or temporary
        os.makedirs(directory, exist_ok=True)
        with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
            seeds = range(options.first, options.first + options.count)
            for seed, outcome, detail in pool.map(lambda s: check(s, options, directory), seeds):
                tally[outcome] = tally.get(outcome, 0) + 1
                if outcome in ("rejected", "unlinkable", "endless", "different", "invalid"):
                    failed += 1
                    print(f"program {seed}: {outcome}: {detail.strip()[:300]}")
    print(", ".join(f"{count} {outcome}" for outcome, count in sorted(tally.items())))
    return failed != 0


if __name__ == "__main__":
    sys.exit(main())
