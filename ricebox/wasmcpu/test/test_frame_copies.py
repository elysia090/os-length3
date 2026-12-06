"""Test guard boundaries and effects independently of the RTL witnesses."""

import copy
import random
import unittest

from frame_copies import ELIDED_COPY, lower_copies


def row(op, at, src=(), dst=(), targets=()):
    return {"op": op, "at": at, "src": list(src), "dst": list(dst),
            "target": [(q, []) for q in targets]}


def evaluate(code, regs, locals_, result, limit=96):
    """Deliberately simple independent evaluator for a synthetic graph."""
    regs, trace = regs.copy(), []
    ip = 0
    for _ in range(limit):
        if ip == len(code):
            return ("return", regs[locals_] if result else None, regs[:locals_], trace)
        inst = code[ip]
        op = inst["op"]
        arg = [regs[i] for i in inst["src"]]
        succ = [q for q, _ in inst["target"]]
        if op == "unreachable":
            return ("trap", inst["at"], regs[:locals_], trace)
        if op == "local.get":
            regs[inst["dst"][0]] = arg[0]
        elif op != ELIDED_COPY:
            trace.append((ip, arg))
            if inst["dst"]:
                regs[inst["dst"][0]] = (91 * sum(arg) + 13 * ip + len(trace)) & 255
        if op in ("br", "return"):
            ip = succ[0]
        elif op == "br_table":
            ip = succ[min(arg[0], len(succ) - 1)]
        elif op == "if":
            ip = ip + 1 if arg[0] else succ[0]
        elif op == "br_if":
            ip = succ[0] if arg[0] else ip + 1
        else:
            ip += 1
    return ("bounded prefix", ip, regs[:locals_], trace)


class FrameCopies(unittest.TestCase):
    def test_read_and_overwrite_same_slot(self):
        code = [row("local.get", 1, [0], [2]), row("effect", 2, [2], [2])]
        mapped, elided = lower_copies(code, 2, 4, returns_value=True)
        self.assertEqual(elided, {1})
        self.assertEqual(mapped[1]["src"], [0])
        self.assertEqual(evaluate(code, [66, 1, 99, 4], 2, True),
                         evaluate(mapped, [66, 1, 99, 4], 2, True))

    def test_another_path_can_enter_before_use(self):
        code = [row("if", 1, [1], targets=[2]), row("local.get", 2, [0], [2]),
                row("effect", 3, [2])]
        self.assertFalse(lower_copies(code, 2, 4, False)[1])

    def test_source_change_kills_forwarding(self):
        code = [row("local.get", 1, [0], [2]), row("effect", 2, [2], [0]),
                row("effect", 3, [2])]
        self.assertFalse(lower_copies(code, 2, 4, False)[1])
        mapped, elided = lower_copies(code[:2], 2, 4, False)
        self.assertEqual(elided, {1})  # Final read precedes the source write.
        self.assertEqual(mapped[1]["src"], [0])

    def test_synthetic_return_observes_a_live_stack_slot(self):
        self.assertFalse(lower_copies([row("local.get", 1, [0], [2])], 2, 3, True)[1])

    def test_all_branch_successors_must_release_the_slot(self):
        code = [row("local.get", 1, [0], [2]), row("if", 2, [2], targets=[3]),
                row("return", 3, targets=[4]), row("effect", 4, [2])]
        self.assertFalse(lower_copies(code, 2, 3, False)[1])
        code[3]["src"] = [1]
        mapped, elided = lower_copies(code, 2, 3, False)
        self.assertEqual(elided, {1})
        self.assertEqual(mapped[1]["src"], [0])

    def test_fresh_effects_on_4096_graphs(self):
        rng = random.Random(20261207)
        n_elided = 0
        for _ in range(4096):
            slots, size = rng.randrange(3, 8), rng.randrange(1, 14)
            locals_ = rng.randrange(1, slots)
            returns = bool(rng.randrange(2))
            code = []
            for pc in range(size):
                op = rng.choice(["effect", "effect", "local.get", "local.get", "local.get",
                                 "if", "br_if", "br", "br_table", "unreachable"])
                if op == "local.get":
                    src, dst, exits = [rng.randrange(locals_)], [rng.randrange(locals_,slots)], []
                elif op == "effect":
                    src = [rng.randrange(slots) for _ in range(rng.randrange(4))]
                    dst, exits = [rng.randrange(slots)] if rng.randrange(2) else [], []
                else:
                    num = {"if": 1, "br_if": 1, "br": 1, "br_table": 3}.get(op, 0)
                    src = [rng.randrange(slots)] if op in ("if", "br_if", "br_table") else []
                    dst, exits = [], [rng.randrange(size+1) for _ in range(num)]
                code.append(row(op, pc+1, src, dst, exits))
            snapshot = copy.deepcopy(code)
            new, elided = lower_copies(code, locals_, slots, returns)
            self.assertEqual(code, snapshot)  # The reference was not modified.
            n_elided += len(elided)
            for _ in range(2):
                values = [rng.randrange(256) for _ in range(slots)]
                self.assertEqual(evaluate(code, values, locals_, returns),
                                 evaluate(new, values, locals_, returns))
        self.assertGreater(n_elided, 1000)


if __name__ == "__main__":
    unittest.main()
