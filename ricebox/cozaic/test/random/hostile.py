"""Give the compiler programs that are wrong in every way a program can be, built with the sanitizers.

    python3 hostile.py [--cc gcc] [--seconds N] [--first N] [--jobs N] [--keep DIR]

Each job alters the programs of this test directory (hostile.c). A fault, a
program that takes seconds, and one that leaves something behind for the next
are defects; what caused one is kept in DIR, one for each place.
"""
import argparse
import concurrent.futures
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
BASE = HERE.parent.parent
LARGEST = 96 * 1024
SANITIZE = ["-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-fno-omit-frame-pointer"]


def build(cc, directory):
    sources = [p for part in ("compiler", "preprocess") for p in sorted((BASE / "src" / part).rglob("*.c"))]
    flags = [cc, "-std=gnu11", "-O1", "-g", *SANITIZE, "-c"]

    def one(source):
        made = directory / (str(source.relative_to(BASE)).replace("/", "_") + ".o")
        # The harness measures what is reached; it is not itself measured.
        cover = [] if source == HERE / "hostile.c" else ["-fsanitize-coverage=trace-pc"]
        subprocess.run([*flags, *cover, source, "-o", made], check=True)
        return made

    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        objects = list(pool.map(one, [*sources, HERE / "hostile.c"]))
    subprocess.run([cc, *SANITIZE, *objects, "-o", directory / "hostile"], check=True)
    return directory / "hostile"


def programs(directory):
    """The tests' own programs, each of the language check's as one, and some of each generator's."""
    found = [p for p in sorted(BASE.glob("test/**/*.c")) if p != HERE / "hostile.c" and p.stat().st_size < 20000]
    for name in ("accepted", "rejected"):
        text = (BASE / "test/language" / f"{name}.txt").read_text()
        for i, part in enumerate(re.split(r"(?m)^////.*\n", text)[1:]):
            found.append(directory / f"{name}-{i}.c")
            found[-1].write_text(part)
    for generator in ("generate", "loops", "nests", "towers", "flow", "memory", "calls"):
        for seed in range(1, 9):
            made = subprocess.run([sys.executable, HERE / f"{generator}.py", str(seed)], capture_output=True, check=True).stdout
            if len(made) < 20000:
                found.append(directory / f"{generator}-{seed}.c")
                found[-1].write_bytes(made)
    return found


def job(number, options, directory, tool, given):
    shared, until, seed, said, faults = directory / f"now-{number}", time.time() + options.seconds, options.first + number, [], {}
    while (left := int(until - time.time())) > 0:
        ran = subprocess.run([tool, shared, str(seed), str(left), *given], capture_output=True, text=True, errors="replace",
                             env={**os.environ, "ASAN_OPTIONS": "detect_leaks=0:abort_on_error=1:handle_abort=1"})
        if ran.returncode == 0:
            said.append(ran.stdout.strip())
            break
        memory = shared.read_bytes()
        frames = re.findall(r"#\d+ 0x\w+ in (\w+) \S*/src/(\S+)", ran.stderr)
        what = next((line for line in ran.stderr.splitlines() if re.search("runtime error|ERROR: Addr|another object|too long", line)), ran.stderr[:200])
        faults.setdefault(str(frames[:1] or what), (what.strip()[:300], frames[:4], memory[:int.from_bytes(memory[LARGEST:], "little")]))
        seed += 1000
    return said, faults


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cc", default="gcc")
    parser.add_argument("--seconds", type=int, default=40)
    parser.add_argument("--first", type=int, default=1)
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--keep", type=pathlib.Path)
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as temporary:
        directory = pathlib.Path(temporary)
        tool, given = build(options.cc, directory), programs(directory)
        with concurrent.futures.ThreadPoolExecutor(options.jobs) as pool:
            done = list(pool.map(lambda n: job(n, options, directory, tool, given), range(options.jobs)))
    faults = {}
    for said, found in done:
        print("\n".join(said))
        faults.update(found)
    if options.keep:
        options.keep.mkdir(parents=True, exist_ok=True)
    for i, (what, frames, program) in enumerate(faults.values()):
        print(f"fault: {what}\n    " + " < ".join(f"{name} {place}" for name, place in frames))
        if options.keep:
            (options.keep / f"{i}.c").write_bytes(program)
    sys.exit(bool(faults))


if __name__ == "__main__":
    main()
