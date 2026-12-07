"""Remove unobservable local-entry writes without changing the frame RAM."""

from dataclasses import dataclass

from frame_flow import liveness


def reads_before_def(code, local_count):
    """Only local entry values matter here; the return reads a stack slot."""
    before, _ = liveness(code, local_count)
    return before[0]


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
