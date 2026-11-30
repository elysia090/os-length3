"""Exhaustive/native oracle and portable Wasm fixture for the exact model."""

import ctypes as C
from functools import cache
from hashlib import sha256
import itertools as I
import json
from pathlib import Path
import random
import struct
import sys

LEAF, SERIES, ALL = range(3)
U64_MAX = (1 << 64) - 1
SEED = 30695


class Node(C.Structure):
    _fields_ = [
        ("duration", C.c_uint64),
        ("left", C.c_uint32),
        ("right", C.c_uint32),
        ("op", C.c_uint32),
    ]


assert C.sizeof(Node) == struct.calcsize("<QIII4x") == 24


@cache
def shapes(leaves):
    if leaves == 1:
        return (None,)
    return tuple((l, r) for n in range(1, leaves)
                 for l in shapes(n) for r in shapes(leaves - n))


def emit(shape, weights, ops):
    nodes = []

    def visit(tree):
        if tree is None:
            node = (next(weights), 0, 0, LEAF)
        else:
            a, b = map(visit, tree)
            node = (0, a, b, next(ops))
        nodes.append(node)
        return len(nodes) - 1

    visit(shape)
    return nodes


def evaluate(nodes, removed_id=-1, requested=0):
    values = []
    for i, (duration, l, r, op) in enumerate(nodes):
        if op == LEAF:
            values.append(max(0, duration - requested) if i == removed_id else duration)
        elif op == SERIES:
            values.append(values[l] + values[r])
        else:
            assert op == ALL
            values.append(max(values[l], values[r]))
    return values[-1]


def queries(nodes):
    return ((i, d) for i, (x, _, _, op) in enumerate(nodes) if op == LEAF
            for d in (0, 1, x // 2, x, min(U64_MAX, x + 1), U64_MAX))


def check(lib, nodes, requested, valid=True):
    n = len(nodes)
    nn = (Node * n)(*(Node(*node) for node in nodes))
    caps, parents, endpoint = (C.c_uint64 * n)(), (C.c_uint8 * n)(), C.c_uint64()
    ok = lib.yawn_index(nn, n, caps, parents, C.byref(endpoint))
    assert ok == valid, (nodes, ok, valid)
    if not ok:
        return {"nodes": serialize(nodes), "invalid": True}

    t = evaluate(nodes)
    assert endpoint.value == t
    result = []
    for i, d in requested:
        expected = t - evaluate(nodes, i, d)
        addr = C.cast(C.byref(caps, 8 * i), C.POINTER(C.c_uint64))
        actual = lib.yawn_gain(addr, d)
        assert actual == expected, (i, d, actual, expected, nodes)
        result.append((i, str(d), str(expected)))
    return {"nodes": serialize(nodes), "endpoint": str(t), "queries": result}


def serialize(nodes):
    return [(str(w), l, r, op) for w, l, r, op in nodes]


def attach(nodes, op, l, r):
    nodes.append((0, l, r, op))
    return len(nodes) - 1


def fold(nodes, ids, op):
    if len(ids) == 1:
        return ids[0]
    mid = len(ids) // 2
    l, r = fold(nodes, ids[:mid], op), fold(nodes, ids[mid:], op)
    return attach(nodes, op, l, r)


def release_fixture(root):
    # Real release file inventory and byte counts, not observed latency.
    paths = sorted(p for p in root.rglob("*") if p.is_file() and not p.is_symlink())
    assert len(paths) > 1000, "use the unpacked release for this test"
    nodes = []
    sha = sha256()
    total_bytes = 0
    bucket = []
    shards = []
    for path in paths:
        size = path.stat().st_size
        total_bytes += size
        sha.update(struct.pack("<Q", size))
        sha.update(path.relative_to(root).as_posix().encode("utf-8") + b"\0")
        bucket.append(len(nodes))
        nodes.append((max(1, (size + 4095) // 4096), 0, 0, LEAF))
        if len(bucket) == 32:
            shards.append(fold(nodes, bucket, SERIES))
            bucket = []
    if bucket:
        shards.append(fold(nodes, bucket, SERIES))
    fold(nodes, shards, ALL)
    return nodes, len(paths), total_bytes, sha.hexdigest()


def main(shared_library, output_dir, root):
    lib = C.CDLL(str(shared_library.resolve()))
    lib.yawn_index.argtypes = [
        C.POINTER(Node), C.c_size_t, C.POINTER(C.c_uint64),
        C.POINTER(C.c_uint8), C.POINTER(C.c_uint64),
    ]
    lib.yawn_index.restype = C.c_int
    lib.yawn_gain.argtypes = [C.POINTER(C.c_uint64), C.c_uint64]
    lib.yawn_gain.restype = C.c_uint64

    cases = []
    tested_trees = tested_queries = 0
    for count in range(1, 5):
        for shape, weights, ops in I.product(shapes(count), I.product(range(4), repeat=count),
                                              I.product((SERIES, ALL), repeat=count - 1)):
            nodes = emit(shape, iter(weights), iter(ops))
            result = check(lib, nodes, queries(nodes))
            tested_trees += 1
            tested_queries += len(result["queries"])
            if tested_trees % 103 == 1:
                cases.append(result)

    # An open interval, endpoint tie, singleton, and all unsigned edge cases.
    for nodes in [
        [(U64_MAX, 0, 0, LEAF)],
        [(0, 0, 0, LEAF)],
        [(U64_MAX - 1, 0, 0, LEAF), (1, 0, 0, LEAF), (0, 0, 1, SERIES)],
        [(U64_MAX, 0, 0, LEAF), (U64_MAX - 1, 0, 0, LEAF), (0, 0, 1, ALL)],
        [(70, 0, 0, LEAF), (70, 0, 0, LEAF), (0, 0, 1, ALL)],
        [(70, 0, 0, LEAF), (63, 0, 0, LEAF), (0, 0, 1, ALL)],
    ]:
        cases.append(check(lib, nodes, queries(nodes)))

    for nodes in [
        [],
        [(1, 0, 0, LEAF), (2, 0, 0, LEAF)],  # detached leaf
        [(1, 0, 0, LEAF), (0, 0, 0, ALL)],  # repeated child
        [(1, 0, 0, LEAF), (0, 0, 1, ALL)],  # current node
        [(1, 0, 0, LEAF), (0, 0, 2, SERIES)],  # forward reference
        [(1, 0, 0, LEAF), (2, 0, 0, LEAF), (0, 0, 1, ALL), (0, 0, 2, SERIES)],
        [(1, 0, 0, 3)],  # unknown operator
        [(U64_MAX, 0, 0, LEAF), (1, 0, 0, LEAF), (0, 0, 1, SERIES)],  # overflow
    ]:
        cases.append(check(lib, nodes, (), valid=False))

    # Very tall tree: no implicit requirement of balance or recursion depth.
    sp = [(4, 0, 0, LEAF)]
    for i in range(4096):
        l = len(sp)
        sp.append((i % 3, 0, 0, LEAF))
        attach(sp, SERIES if i % 2 else ALL, l - 1, l)
    cases.append(check(lib, sp, [(0, 1), (1, U64_MAX), (len(sp) - 2, 2)]))

    nodes, count, total_bytes, digest = release_fixture(root)
    rng = random.Random(SEED)
    population = [i for i, (x, l, r, op) in enumerate(nodes) if op == LEAF]
    observed = rng.sample(population, 256)
    # Also query the heaviest shard's leaves so this isn't only zero-gain cases.
    all_baselines = []
    for w, l, r, op in nodes:
        if op == LEAF:
            total = w
        elif op == SERIES:
            total = all_baselines[l] + all_baselines[r]
        else:
            total = max(all_baselines[l], all_baselines[r])
        all_baselines.append(total)

    def critical_shard(node):
        _, l, r, op = nodes[node]
        if op == ALL:
            return critical_shard(l if all_baselines[l] >= all_baselines[r] else r)
        if op == SERIES:
            return critical_shard(l) + critical_shard(r)
        return [node]

    observed = sorted(set(observed + critical_shard(len(nodes) - 1)))
    cases.append(check(lib, nodes, [(i, min(nodes[i][0], 64)) for i in observed]))
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "fixtures.json").write_text(json.dumps(cases, separators=(",", ":")))
    # Host benchmark uses only the regular-size release case and native layout.
    with (output_dir / "inventory.bin").open("wb") as dst:
        dst.write(struct.pack("<I", len(nodes)))
        for node in nodes:
            dst.write(struct.pack("<QIII4x", *node))
    print(f"Native oracle: {tested_trees} exhaustive trees, {tested_queries} exhaustive queries")
    print(f"Native oracle: {len(observed)} additional release queries, including critical shard")
    print(f"Release inventory: {count} regular non-symlink files, {len(nodes)} nodes, {total_bytes} bytes")
    print(f"Release inventory SHA256 (size+path): {digest}")
    print(f"Wasm fixture: {len(cases)} cases, {sum(len(c.get('queries', [])) for c in cases)} queries")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
