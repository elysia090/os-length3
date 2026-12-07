"""Forward a private local.get into its uses, within one basic block."""

from frame_flow import liveness


ELIDED_COPY = "forwarded.copy"


def lower_copies(code, local_count, slot_count, returns_value):
    """Return new rows and the original byte offsets of the elided copies.

    Local.get defines a stack slot using a private local. Retarget reads
    only while that local is unchanged and no other predecessor can enter
    the window. If the live range escapes that window, keep the Wasm move.
    """
    # A virtual return reads the first operand stack slot, not a local.
    outputs = [local_count] if returns_value else []
    before, after = liveness(code, slot_count, outputs)
    entries = {0, len(code)}
    for pc, row in enumerate(code):
        targets = row.get("target", ())
        if targets or row["op"] == "unreachable":
            entries.add(pc + 1)
            entries.update(q for q, _ in targets)

    rows = [dict(row) for row in code]
    elided = set()
    for pc, row in enumerate(rows):
        if row["op"] != "local.get":
            continue
        (source,), (copy,) = row["src"], row["dst"]
        if source is None or copy is None or not 0 <= source < local_count <= copy < slot_count:
            raise ValueError("local.get is not a move from a local to an operand slot")
        bit = 1 << copy
        uses = []
        safe = not after[pc] & bit
        if not safe:
            for cursor in range(pc + 1, len(rows)):
                if cursor in entries:
                    safe = not before[cursor] & bit
                    break
                user = rows[cursor]
                if copy in user["src"]:
                    uses.append(user)
                if copy in user["dst"]:
                    # Its operand reads precede the overwrite.
                    safe = True
                    break
                if not after[cursor] & bit:
                    safe = True
                    break
                if source in user["dst"] or user.get("target") or user["op"] == "unreachable":
                    break

        if safe:
            for user in uses:
                user["src"] = [source if r == copy else r for r in user["src"]]
            elided.add(row["at"])
            row.update(op=ELIDED_COPY, src=[], dst=[])

    # Liveness computed before the pass remains conservative for later
    # candidates: rewrites remove reads of stack slots and add reads only
    # of locals, and never remove a local write or change the CFG.
    return rows, elided


def lower_functions(module):
    """No input state or runtime trace enters this lowering."""
    functions = []
    elided = set()
    for f in module["functions"]:
        typ = module["types"][f["type"]]
        rows, addresses = lower_copies(
            f["code"], len(f["locals"]), f["register_count"], bool(typ["results"]))
        functions.append({**f, "code": rows})
        elided.update(addresses)
    return functions, elided
