"""Independent exact path oracle for zero-initialization liveness."""

import random
import unittest

from frame_init import layout, reads_before_def


def node(op="nop", reads=(), writes=(), targets=()):
    return {"op": op, "src": list(reads), "dst": list(writes),
            "target": [(q, []) for q in targets]}


def required_by_reachability(code, count):
    # For one slot, enumerate reachable PCs before that slot's first write.
    # This is intentionally a different algorithm from the backwards bitset.
    needed = 0
    for slot in range(count):
        seen = set()
        queue = [0]
        while queue:
            pc = queue.pop()
            if pc in seen or pc == len(code):
                continue
            seen.add(pc)
            row = code[pc]
            if slot in row["src"]:
                needed |= 1 << slot
                break
            if slot in row["dst"] or row["op"] == "unreachable":
                continue
            if row["op"] not in ("br", "else", "br_table", "return"):
                queue.append(pc + 1)
            queue.extend(to for to, moves in row["target"] if not moves)
    return needed


class FrameInit(unittest.TestCase):
    def test_same_instruction_reads_before_writes(self):
        self.assertEqual(reads_before_def([node(reads=[0], writes=[0])], 1), 1)

    def test_every_entry_path_defines_slot(self):
        code = [node("if", targets=[3]), node(writes=[1]), node("br", targets=[4]),
                node(writes=[1]), node(reads=[1])]
        self.assertEqual(reads_before_def(code, 2), 0)
        code[3] = node()  # A single branch can reach the read without a write.
        self.assertEqual(reads_before_def(code, 2), 2)

    def test_backedge_and_unreachable_trap(self):
        code = [node("br", targets=[2]), node(reads=[2]), node("if", targets=[1]),
                node("unreachable"), node(reads=[1])]
        self.assertEqual(reads_before_def(code, 3), 4)
        plan = layout(code, 1, 3)
        self.assertEqual(plan.zero_end, 2)
        self.assertEqual(plan.remap([0, 1, 2, 3, 4]), [0, 2, 1, 3, 4])

    def test_refuse_nontrivial_join_moves(self):
        code = [node("br", targets=[1])]
        code[0]["target"] = [(1, [[0, 1]])]
        with self.assertRaises(ValueError):
            layout(code, 0, 2)

    def test_reachability_oracle_on_4096_graphs(self):
        rng = random.Random(20261206)
        for _ in range(4096):
            count, size = rng.randrange(1, 8), rng.randrange(1, 12)
            params = rng.randrange(count + 1)
            code = []
            for _ in range(size):
                op = rng.choice(["nop", "nop", "br", "if", "br_if", "br_table", "unreachable"])
                kind = {"br": 1, "if": 1, "br_if": 1, "br_table": 3}.get(op, 0)
                n = rng.randrange(count)
                src = [n] if op != "unreachable" and rng.randrange(2) else []
                dst = [rng.randrange(count)] if not kind and op != "unreachable" and rng.randrange(2) else []
                code.append(node(op, src, dst, [rng.randrange(size + 1) for _ in range(kind)]))
            needed = required_by_reachability(code, count)
            self.assertEqual(reads_before_def(code, count), needed)
            plan = layout(code, params, count)
            self.assertEqual(sorted(plan.local_slots), list(range(count)))
            self.assertEqual(plan.remap(range(params)), list(range(params)))
            self.assertEqual(plan.remap([count, count+1]), [count, count+1])
            for i in range(params, count):
                self.assertEqual(plan.local_slots[i] < plan.zero_end, bool(needed & (1 << i)))


if __name__ == "__main__":
    unittest.main()
