"""Frame-slot dataflow for validated control without nonempty join moves."""

from collections import deque


UNCONDITIONAL = {"br", "br_table", "return", "else"}


def successors(code):
    """Complete control-flow graph for the witness (no parallel join copies)."""
    count = len(code)
    for pc, ins in enumerate(code):
        targets = ins.get("target", ())
        if any(copies or not 0 <= to <= count for to, copies in targets):
            raise ValueError("local initialization proof does not cover this edge")
        op = ins["op"]
        if op == "unreachable":
            yield ()
        elif op in UNCONDITIONAL:
            if not targets:
                raise ValueError("branch missing target")
            yield tuple(to for to, _ in targets)
        else:
            yield (pc + 1, *(to for to, _ in targets))
    yield ()  # The synthesized function return, with no local-register reads.


def bitset(slots, stop):
    bits = 0
    for slot in slots:
        if slot is not None and 0 <= slot < stop:
            bits |= 1 << slot
    return bits


def liveness(code, slot_count, outputs=()):
    """Least live-slot sets before and after each row, including virtual return."""
    exits = tuple(successors(code))
    predecessors = [[] for _ in exits]
    for pc, edges in enumerate(exits):
        for target in dict.fromkeys(edges):
            predecessors[target].append(pc)

    reads = [bitset(ins["src"], slot_count) for ins in code]
    writes = [bitset(ins["dst"], slot_count) for ins in code]
    live = [*reads, bitset(outputs, slot_count)]
    work = deque(range(len(code) - 1, -1, -1))
    queued = set(work)
    while work:
        pc = work.popleft()
        queued.remove(pc)
        before = reads[pc]
        for target in exits[pc]:
            before |= live[target] & ~writes[pc]
        if before != live[pc]:
            live[pc] = before
            for pred in predecessors[pc]:
                if pred not in queued:
                    work.append(pred)
                    queued.add(pred)
    after = [0] * len(exits)
    for pc, edges in enumerate(exits):
        for q in edges:
            after[pc] |= live[q]
    return live, after
