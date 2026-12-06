"""Remove unobservable local-entry writes without changing the frame RAM."""

from collections import deque
from dataclasses import dataclass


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


def reads_before_def(code, local_count):
    """Least may-read-before-def solution; a return observes stack slots only."""
    exits = tuple(successors(code))
    predecessors = [[] for _ in exits]
    for pc, edges in enumerate(exits):
        for target in dict.fromkeys(edges):
            predecessors[target].append(pc)

    reads = [bitset(ins["src"], local_count) for ins in code]
    writes = [bitset(ins["dst"], local_count) for ins in code]
    live = [*reads, 0]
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
    # The fixed point even includes backwards edges and repeated joins.
    return live[0]


@dataclass(frozen=True)
class FrameLayout:
    # Parameter prefix is still written by the argument binding phase.
    # Only the contiguous interval [param_count, zero_end) needs zero writes.
    zero_end: int
    local_slots: tuple[int, ...]

    def remap(self, slots):
        return [self.local_slots[i] if i is not None and 0 <= i < len(self.local_slots) else i
                for i in slots]


def layout(code, param_count, local_count):
    """A permutation of local slots only; operand stack and frame size fixed."""
    if not 0 <= param_count <= local_count:
        raise ValueError("invalid locals or arity")
    live = reads_before_def(code, local_count)
    keep = [i for i in range(param_count, local_count) if live & (1 << i)]
    omit = [i for i in range(param_count, local_count) if not live & (1 << i)]
    slots = list(range(local_count))
    for new, old in enumerate((*keep, *omit), param_count):
        slots[old] = new
    return FrameLayout(param_count + len(keep), tuple(slots))
