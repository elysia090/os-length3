#!/usr/bin/env python3
"""Compare native and Chrome ELF generation on one idle CPU. See elf.md."""
import argparse
from collections import defaultdict
import json
import os
from pathlib import Path
import random
import shutil
from statistics import mean, median
import subprocess
import time

HERE = Path(__file__).resolve().parent
VARIANTS = ("base", "table")
# Actual Cozaic fixtures, calls/sample, warmup calls. No generated timing source.
CASES = {
    "other": ("fixtures/source", 1800, 1200),
    "keywords": ("fixtures/source", 360, 400),
    "core": ("abi/fixture", 150, 180),
    "peer": ("abi/fixture", 1250, 700),
    "token_words": ("fixtures/source", 450, 400),
    "lp64_truth": ("fixtures/source", 190, 200),
    "stack": ("abi/stack", 95, 100),
}
LOOKUP_CASES = {name: (None, 120, 240) for name in
                ("local_early", "local_late", "function_early", "function_late")}


OBJECT_CASES = {name: (None, calls, calls * 2) for name, calls in
                (("global_early", 100), ("global_late", 100),
                 ("static_ascending", 32), ("static_descending", 32))}


def generated_source(name):
    kind, position = name.split("_")
    if kind == "static":
        indices = range(1024) if position == "ascending" else range(1023, -1, -1)
        entries = "".join(f"[{i}]=&target,\n" for i in indices)
        return "extern int target;\nint *const addresses[]={\n" + entries + "};\n"
    if kind == "global":
        target = "cell000" if position == "early" else "cell095"
        names = "".join(f"extern unsigned cell{i:03d};\n" for i in range(96))
        return names + "unsigned total(void){ unsigned sum=0;\n" + f"sum+={target};\n"*257 + "return sum;\n}\n"
    if kind == "local":
        target = "var095" if position == "early" else "var000"
        names = "".join(f"unsigned var{i:03d}={i};\n" for i in range(96))
        return "unsigned scoped(void){\n" + names + f"{target}+=1;\n"*257 + f"return {target};\n}}\n"
    target = "fn000" if position == "early" else "fn095"
    names = "".join(f"unsigned fn{i:03d}(void);\n" for i in range(96))
    return names + "unsigned caller(void){unsigned sum=0;\n" + f"sum+={target}();\n"*257 + "return sum;\n}\n"


def prepare(out, checkouts):
    cc = os.environ.get("CC", "cc")
    corpus = out / "corpus"
    (corpus / "local").mkdir(parents=True)
    tests = checkouts[1] / "test"
    paths = {}
    for name, (folder, _, _) in CASES.items():
        source = corpus / (name + ".c")
        if folder is None:
            source.write_text(generated_source(name))
        else:
            shutil.copy(tests / folder / source.name, source)
        paths[name] = str(source)
    shutil.copy(tests / "fixtures/source/local/lp64_transport.h", corpus / "local")
    expanded = corpus / "lp64_truth.raw.c"
    expanded.write_bytes(subprocess.check_output([cc, "-E", "-P", "-x", "c", paths["lp64_truth"]]))
    paths["lp64_truth"] = str(expanded)
    for v, cozaic in zip(VARIANTS, checkouts):
        binaries = out / v / "bin"
        binaries.mkdir(parents=True)
        subprocess.run(["sh", cozaic / "build.sh", binaries], check=True)
        # The old names belong to historical benchmark checkouts only.
        core = next(cozaic / name for name in ("src/compiler/c-to-elf.c",
                    "src/c_x86_64_elf.c", "src/compiler.c") if (cozaic / name).is_file())
        subprocess.run([cc, "-std=c11", "-O2", HERE / "elf-resident.c", core,
                        "-o", binaries / "session"], check=True)
        for name, src in paths.items():
            obj = binaries / (name + ".expected.o")
            subprocess.run([binaries / "cozaic", "-c", src, "-o", obj], check=True)
            assert obj.read_bytes() == (out / "base/bin" / obj.name).read_bytes(), name
    return paths


def schedule(stage, paths):
    cold = stage == "cold"
    names = ["other", "core"] if cold else list(CASES)
    groups, seed = (28, 985) if cold else (36, 881)
    rng = random.Random(seed)
    flips = {}
    for name in names:
        order = [VARIANTS, VARIANTS[::-1]] * (groups // 2)
        rng.shuffle(order)
        flips[name] = order
    events = []
    for block in range(groups):
        cases = names[:]
        rng.shuffle(cases)
        for name in cases:
            pair = flips[name][block]
            for v in (pair if cold else pair + pair[::-1]):
                events.append(dict(block=block, case=name, variant=v, iters=1 if cold else CASES[name][1]))
    return dict(stage=stage, groups=groups, variants=VARIANTS, names=names, paths=paths,
                warm={k: v[2] for k, v in CASES.items()}, events=events)


def fnv32(data):
    result = 2166136261
    for byte in data:
        result = ((result ^ byte) * 16777619) & 0xffffffff
    return result


def native(out, plan, dest):
    cold = plan["stage"] == "cold"
    artifacts = {n: (out / "base/bin" / (n + ".expected.o")).read_bytes() for n in plan["names"]}
    checks = {n: (len(b), fnv32(b)) for n, b in artifacts.items()}
    sessions = {}

    def sample(v, name, iters):
        src = plan["paths"][name]
        if cold:
            binaries = out / v / "bin"
            obj = binaries / "cold.o"
            start = time.perf_counter_ns()
            subprocess.run([binaries / "cozaic", "-c", src, "-o", obj], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
            us = (time.perf_counter_ns() - start) / 1000
            assert obj.read_bytes() == artifacts[name]
            return us
        session = sessions[v]
        session.stdin.write(f"{iters} {src}\n")
        session.stdin.flush()
        us, size, digest = session.stdout.readline().split()
        assert (int(size), int(digest)) == checks[name]
        return float(us)

    try:
        if not cold:
            for v in VARIANTS:
                sessions[v] = subprocess.Popen([out / v / "bin/session"], stdin=subprocess.PIPE,
                                               stdout=subprocess.PIPE, text=True, bufsize=1)
        for v in VARIANTS:
            for name in plan["names"]:
                sample(v, name, 1 if cold else plan["warm"][name])
        with dest.open("w") as f:
            for event in plan["events"]:
                us = sample(event["variant"], event["case"], event["iters"])
                print(json.dumps(dict(event, us=us)), file=f, flush=True)
    finally:
        for process in sessions.values():
            process.stdin.close()
            if process.wait(timeout=15):
                raise RuntimeError("Resident compiler session failed")


def summarize(file):
    blocks = defaultdict(lambda: defaultdict(lambda: defaultdict(list)))
    for line in file.read_text().splitlines():
        sample = json.loads(line)
        blocks[sample["case"]][sample["block"]][sample["variant"]].append(sample["us"])
    result = {}
    for name, rows in blocks.items():
        samples = {v: [mean(row[v]) for row in rows.values()] for v in VARIANTS}
        ratios = [new / old for new, old in zip(samples["table"], samples["base"])]
        rng = random.Random(0x444)
        bootstrap = sorted(median(rng.choices(ratios, k=len(ratios))) for _ in range(2500))
        result[name] = {
            "medianUs": {v: median(s) for v, s in samples.items()},
            "medianPairedRatio95": {"table": [median(ratios), bootstrap[62], bootstrap[2437]]},
        }
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--identifier-lookup", action="store_true",
                        help="include controlled early and late identifier lookups")
    parser.add_argument("--object-lookup", action="store_true",
                        help="include file-scope names and reordered pointer initializers")
    for key in ("baseline", "candidate", "out"):
        parser.add_argument(key, type=Path)
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        parser.error("use a new, empty output directory")
    if args.identifier_lookup:
        CASES.update(LOOKUP_CASES)
    if args.object_lookup:
        CASES.update(OBJECT_CASES)
    evidence = out / "evidence"
    evidence.mkdir()
    paths = prepare(out, [args.baseline.resolve(), args.candidate.resolve()])
    for stage in ("confirm", "cold"):
        plan = schedule(stage, paths)
        plan_path = evidence / (stage + ".plan.json")
        plan_path.write_text(json.dumps(plan))
        native(out, plan, evidence / (stage + ".native.jsonl"))
        subprocess.run(["node", HERE / "elf-worker.cjs", out, plan_path,
                        evidence / (stage + ".chrome.jsonl")], check=True)
        summary = {k: summarize(evidence / f"{stage}.{k}.jsonl") for k in ("native", "chrome")}
        (evidence / (stage + ".summary.json")).write_text(json.dumps(summary, indent=2) + "\n")
        print(stage, json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
