"""Drive the native decision API through a fixed read-only workload.

Logical ticks from the declared gate are not the separate process wall clock.
The child is a fixture, not a command runner in Yawn.
"""

import ctypes as C
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time


class Observation(C.Structure):
    _fields_ = [("ticks", C.c_uint64), ("status", C.c_uint32)]


class Probe(C.Structure):
    _fields_ = [("cost", C.c_uint64), ("support", C.c_uint64 * 2)]


class Case(C.Structure):
    _fields_ = [
        ("observations", C.c_size_t),
        ("probes", C.c_size_t),
        ("separating", C.c_uint64),
        ("outcomes", Observation * 64),
        ("catalogue", Probe * 64),
    ]


def episode(shift, world, artifact):
    if shift not in (4, 5, 6) or world not in (0, 1):
        raise SystemExit(2)
    # Register two real ways of emitting the same local artifact. Readiness
    # is controlled by the fixture's logical clock, not physical sleeping.
    worker = world == 0 and 21 - shift <= 16
    if worker:
        sys.stdout.buffer.write(artifact.read_bytes())
    else:
        with artifact.open("rb") as stream:
            shutil.copyfileobj(stream, sys.stdout.buffer, 257)
    sys.stdout.buffer.flush()
    print(json.dumps({"applied": shift, "logical_tick": 16 if worker else 32}),
          file=sys.stderr)


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def replay(shared, artifact):
    lib = C.CDLL(str(shared.resolve()))
    lib.yawn_prepare.argtypes = [
        C.POINTER(Case), C.POINTER(Observation), C.c_size_t,
        C.POINTER(Probe), C.c_size_t,
    ]
    lib.yawn_choose.argtypes = [C.POINTER(Case), C.c_uint64]
    lib.yawn_decode.argtypes = [C.POINTER(Case), C.c_size_t, C.POINTER(Observation)]
    for name in ("yawn_prepare", "yawn_choose", "yawn_decode"):
        getattr(lib, name).restype = C.c_int

    source = artifact.resolve()
    expected = source.read_bytes()
    if not expected:
        raise ValueError("expected a nonempty artifact")
    digest = sha256(expected).hexdigest()
    fixed = (Observation * 2)(Observation(16, 0), Observation(32, 0))
    support = (Probe * 3)(
        Probe(4, (C.c_uint64 * 2)(2, 2)),
        Probe(5, (C.c_uint64 * 2)(1, 2)),
        Probe(6, (C.c_uint64 * 2)(1, 2)),
    )
    case = Case()
    ptr = C.byref(case)
    require(lib.yawn_prepare(ptr, fixed, len(fixed), support, len(support)), "invalid fixture")
    invoked = []

    def run(grants):
        choice = lib.yawn_choose(ptr, grants)
        require(choice >= 0 and (grants >> choice) & 1, "no permitted separating probe")
        shift = case.catalogue[choice].cost
        observations = []
        for label in (0, 1):
            invoked.append(shift)
            command = [sys.executable, __file__, "--episode", str(shift), str(label), source]
            start = time.perf_counter_ns()
            result = subprocess.run(command, capture_output=True, timeout=10, check=False)
            elapsed = time.perf_counter_ns() - start
            # Treat as comparable only after status, exact artifact bytes,
            # and actual control acknowledgement have all been checked.
            require(result.returncode == 0 and result.stdout == expected and elapsed > 0,
                    "output or endpoint mismatch")
            trace = json.loads(result.stderr)
            require(trace["applied"] == shift, "treatment not applied")
            observed = Observation(trace["logical_tick"], result.returncode)
            require(lib.yawn_decode(ptr, choice, C.byref(observed)) == label, "unexpected observation")
            observations.append((label, observed.ticks, observed.status, elapsed))
        return choice, shift, tuple(observations)

    initial_grant = 0b111
    previous = run(initial_grant)
    require(previous[1] == 5, "incorrect initial choice")
    historical = json.dumps(previous).encode()
    permitted = initial_grant ^ (1 << previous[0])
    replacement = run(permitted)
    require(replacement[1] == 6 and replacement[0] != previous[0], "incorrect new choice")
    for label, ticks, status, _elapsed in previous[2]:
        old = Observation(ticks, status)
        require(lib.yawn_decode(ptr, previous[0], C.byref(old)) == label, "prior proof was not retained")
    require(json.dumps(previous).encode() == historical, "historical measurement changed")
    require(invoked == [5, 5, 6, 6] and source.read_bytes() == expected,
            "unexpected invocation or input change")

    print(json.dumps({
        "observation_certificate": {"separating_slots": case.separating, "retained": True},
        "prior_measurement": {
            "probe": previous[1], "still_historical": True, "samples": previous[2]
        },
        "current_choice": {"probe": replacement[1], "previous_choice_current": False,
                           "samples": replacement[2]},
        "actual_invocations": invoked,
        "equivalent_artifact": {"bytes": len(expected), "sha256": digest},
        "sample_fields": ["label", "logical_tick", "status", "child_wall_ns"],
    }, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--episode":
        episode(int(sys.argv[2]), int(sys.argv[3]), Path(sys.argv[4]))
    else:
        replay(*map(Path, sys.argv[1:]))
