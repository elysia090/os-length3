"""Independent software executor of the checked register IR (not RTL)."""
from __future__ import annotations

import argparse
from collections import Counter
from dataclasses import dataclass
from hashlib import sha256
import json
from pathlib import Path
import sys

from frontend_sods import FrontendError, MEM, PAGE_BYTES, load

U32 = 0xFFFFFFFF
MASK = {32: U32, 64: (1 << 64) - 1}
ELIDED = {"block", "loop", "end", "drop"}
ACCESS = {name: (1 << align, store) for name, _, align, store in MEM.values()}


class WasmTrap(RuntimeError):
    """A required trap in admitted WebAssembly semantics."""


class Unsupported(RuntimeError):
    """A limitation of this software witness, not a WebAssembly trap."""


def signed(value, bits):
    value &= (1 << bits) - 1
    sign = 1 << (bits - 1)
    return (value ^ sign) - sign


def integer(op, bits, a, b=0):
    """Wasm integer operations on raw, unsigned register bit patterns."""
    mask = MASK[bits]
    if op == "add":
        return (a + b) & mask
    if op == "sub":
        return (a - b) & mask
    if op == "mul":
        return (a * b) & mask
    if op == "and":
        return a & b
    if op == "or":
        return a | b
    if op == "xor":
        return a ^ b
    if op == "eq":
        return int(a == b)
    if op == "ne":
        return int(a != b)
    if op == "eqz":
        return int(a == 0)
    if op == "shl":
        return (a << (b & (bits - 1))) & mask
    if op == "shr_u":
        return a >> (b & (bits - 1))
    if op == "shr_s":
        return (signed(a, bits) >> (b & (bits - 1))) & mask
    if op == "rotl":
        n = b & (bits - 1)
        return ((a << n) | (a >> (bits - n))) & mask
    if op == "rotr":
        n = b & (bits - 1)
        return ((a >> n) | (a << (bits - n))) & mask
    if op == "clz":
        return bits - a.bit_length()
    if op == "ctz":
        return (a & -a).bit_length() - 1 if a else bits
    if op == "popcnt":
        return a.bit_count()
    if op == "wrap_i64":
        return a & U32
    if op == "extend_i32_u":
        return a & U32
    if op == "extend_i32_s":
        return signed(a, 32) & mask
    if op in ("extend8_s", "extend16_s", "extend32_s"):
        return signed(a, int(op[6:-2])) & mask

    core, _, sign = op.partition("_")
    if sign == "s":
        a, b = signed(a, bits), signed(b, bits)
    if core == "lt":
        return int(a < b)
    if core == "gt":
        return int(a > b)
    if core == "le":
        return int(a <= b)
    if core == "ge":
        return int(a >= b)
    if core in ("div", "rem"):
        if b == 0:
            raise WasmTrap("integer divide by zero")
        # Python rounds negative quotients down; Wasm truncates toward zero.
        q = abs(a) // abs(b)
        if (a < 0) != (b < 0):
            q = -q
        if core == "rem":
            return (a - q * b) & mask
        if sign == "s" and q == 1 << (bits - 1):
            raise WasmTrap("integer overflow")
        return q & mask
    raise Unsupported(f"unimplemented {bits}-bit integer operation {op}")


@dataclass(slots=True)
class Activation:
    function: int
    regs: list[int]
    return_dst: int | None
    ip: int = 0


class MemoryProfile:
    def __init__(self):
        self.fixed = {}
        self.bulk = {}

    def access(self, direction, width, address):
        key = f"{direction}{width}"
        stats = self.fixed.get(key)
        if stats is None:
            stats = self.fixed[key] = Counter()
        last = address + width - 1
        stats["executions"] += 1
        stats["bytes"] += width
        stats["unaligned"] += address % width != 0
        for n in (4, 8, 64, PAGE_BYTES):
            first_word, last_word = address // n, last // n
            stats[f"cross_{n}B"] += first_word != last_word
            stats[f"touched_{n}B_granules"] += 1 + last_word - first_word
        stats["min_address"] = min(stats.get("min_address", address), address)
        stats["max_last_address"] = max(stats.get("max_last_address", last), last)

    def transfer(self, op, dst, n, src=None):
        stats = self.bulk.get(op)
        if stats is None:
            stats = self.bulk[op] = Counter()
        stats["executions"] += 1
        stats["write_bytes"] += n
        stats["zero_length"] += n == 0
        stats["max_size"] = max(stats["max_size"], n)
        if src is not None:
            stats["read_bytes"] += n
            stats["overlap"] += n > 0 and max(src, dst) < min(src, dst) + n
        for direction, first in (("read", src), ("write", dst)):
            if first is None or not n:
                continue
            last = first + n - 1
            lo, hi = f"{direction}_min_address", f"{direction}_max_last_address"
            stats[lo] = min(stats.get(lo, first), first)
            stats[hi] = max(stats.get(hi, last), last)
            for w in (4, 8, 64, PAGE_BYTES):
                stats[f"{direction}_touched_{w}B_granules"] += 1 + last // w - first // w


class RegisterMachine:
    def __init__(self, ir):
        self.ir = ir
        self.fns = ir["functions"]
        self.types = ir["types"]
        self.memory = bytearray(ir["memories"][0]["min"] * PAGE_BYTES if ir["memories"] else 0)
        for segment in ir["data"]:
            first = segment["offset"]
            data = bytes.fromhex(segment["hex"])
            self.memory[first:first + len(data)] = data
        self.globals = [g["value"] & MASK[int(g["type"][1:])] for g in ir["globals"]]
        self.op_counts = Counter()
        self.function_entries = Counter()
        self.pc_counts = Counter()
        self.memory_profile = MemoryProfile()
        self.max_active_frames = 0
        self.max_allocated_registers = 0

    def check_span(self, first, n):
        end = first + n
        if first < 0 or n < 0 or end > len(self.memory):
            raise WasmTrap("out of bounds memory access")
        return end

    def invoke(self, name, args=(), trace=None):
        entry = self.ir["exports"].get(name)
        if entry is None or entry["kind"] != "func":
            raise Unsupported(f"no function export {name!r}")
        return self.run(entry["index"], args, trace)

    def run(self, index, args, trace=None):
        frames = []
        allocated = 0

        def push(index, args, return_dst=None):
            nonlocal allocated
            fn = self.fns[index]
            params = self.types[fn["type"]]["params"]
            if len(args) != len(params):
                raise Unsupported(f"function {index} takes {len(params)} arguments")
            regs = [0] * fn["register_count"]
            for k, (arg, ty) in enumerate(zip(args, params)):
                regs[k] = int(arg) & MASK[int(ty[1:])]
            frames.append(Activation(index, regs, return_dst))
            allocated += len(regs)
            self.max_active_frames = max(self.max_active_frames, len(frames))
            self.max_allocated_registers = max(self.max_allocated_registers, allocated)
            self.function_entries[index] += 1

        push(index, args)
        while frames:
            frame = frames[-1]
            fn = self.fns[frame.function]
            code, regs = fn["code"], frame.regs
            if frame.ip == len(code):
                if trace is not None:
                    trace.write("00000000\n")  # Synthesized return record.
                kind = self.types[fn["type"]]["results"]
                result = regs[len(fn["locals"])] if kind else None
                frames.pop()
                allocated -= len(regs)
                if not frames:
                    return result
                if frame.return_dst is not None:
                    frames[-1].regs[frame.return_dst] = result
                continue

            ins = code[frame.ip]
            frame.ip += 1
            at, op, src, dest = (ins[k] for k in ("at", "op", "src", "dst"))
            self.op_counts[op] += 1
            self.pc_counts[at] += 1
            if op in ELIDED:
                continue
            if trace is not None:
                trace.write(f"{at:08x}\n")
            if None in src:
                raise Unsupported(f"polymorphic unreachable operand executed at wasm 0x{at:x}")
            try:
                if op in ("local.get", "local.set", "local.tee"):
                    regs[dest[0]] = regs[src[0]]
                elif op in ("br", "br_if", "br_table", "return", "if", "else"):
                    taken, arm = True, 0
                    if op == "if":
                        taken = not regs[src[0]]
                    elif op == "br_if":
                        taken = bool(regs[src[0]])
                    elif op == "br_table":
                        arm = min(regs[src[0]], len(ins["target"]) - 1)
                    if taken:
                        next_ip, copies = ins["target"][arm]
                        values = [(d, regs[s]) for d, s in copies]
                        for d, value in values:
                            regs[d] = value
                        frame.ip = next_ip
                elif op == "call":
                    push(ins["imm"], [regs[s] for s in src], dest[0] if dest else None)
                elif op == "call_indirect":
                    signature, table_index = ins["imm"]
                    entries = self.ir["tables"][table_index]["entries"]
                    ix = regs[src[-1]] & U32
                    callee = entries[ix] if ix < len(entries) else None
                    if callee is None or self.types[self.fns[callee]["type"]] != self.types[signature]:
                        raise WasmTrap("call_indirect index/null/type")
                    push(callee, [regs[s] for s in src[:-1]], dest[0] if dest else None)
                elif op == "select":
                    a, b, cond = src
                    regs[dest[0]] = regs[a if regs[cond] else b]
                elif op == "global.get":
                    regs[dest[0]] = self.globals[ins["imm"]]
                elif op == "global.set":
                    self.globals[ins["imm"]] = regs[src[0]]
                elif op in ACCESS:
                    width, store = ACCESS[op]
                    first = (regs[src[0]] & U32) + ins["imm"][1]  # Effective address never wraps.
                    end = self.check_span(first, width)
                    self.memory_profile.access("store" if store else "load", width, first)
                    if store:
                        self.memory[first:end] = (regs[src[1]] & ((1 << (8 * width)) - 1)).to_bytes(width, "little")
                    else:
                        bits = int(op[1:3])
                        value = int.from_bytes(self.memory[first:end], "little", signed=op.endswith("_s"))
                        regs[dest[0]] = value & MASK[bits]
                elif op == "memory.size":
                    regs[dest[0]] = len(self.memory) // PAGE_BYTES
                elif op == "memory.grow":
                    old = len(self.memory) // PAGE_BYTES
                    delta = regs[src[0]] & U32
                    cap = self.ir["memories"][0]["max"]
                    cap = min(32, cap if cap is not None else 32)
                    if delta > cap - old:
                        regs[dest[0]] = U32
                    else:
                        self.memory.extend(b"\0" * (delta * PAGE_BYTES))
                        regs[dest[0]] = old
                elif op == "memory.copy":
                    dst, origin, size = (regs[s] for s in src)
                    end = self.check_span(dst, size)
                    origin_end = self.check_span(origin, size)
                    self.memory_profile.transfer(op, dst, size, origin)
                    self.memory[dst:end] = self.memory[origin:origin_end]
                elif op == "memory.fill":
                    dst, byte, size = (regs[s] for s in src)
                    end = self.check_span(dst, size)
                    self.memory_profile.transfer(op, dst, size)
                    self.memory[dst:end] = bytes([byte & 255]) * size
                elif op == "nop":
                    pass
                elif op == "unreachable":
                    raise WasmTrap("unreachable")
                elif op.startswith(("i32.", "i64.")):
                    bits = int(op[1:3])
                    if not src and op.endswith(".const"):
                        regs[dest[0]] = ins["imm"] & MASK[bits]
                    else:
                        regs[dest[0]] = integer(op[4:], bits, regs[src[0]], regs[src[1]] if len(src) > 1 else 0)
                else:
                    raise Unsupported(f"unimplemented operation {op}")
            except (WasmTrap, Unsupported) as err:
                raise type(err)(f"function {frame.function}, wasm 0x{at:x} ({op}): {err}") from err
        raise AssertionError("a call exited without its function frame")


def digest(b):
    return sha256(b).hexdigest()


def main():
    import argparse
    from contextlib import nullcontext

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("module", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--trace", type=Path)
    args = parser.parse_args()
    mod = load(args.module)
    vm = RegisterMachine(mod)
    binary = args.elf.read_bytes()
    trace_file = args.trace.open("w", encoding="ascii") if args.trace else nullcontext()
    with trace_file as trace:
        start = vm.invoke("sods_alloc", [len(binary)], trace=trace)
        vm.memory[start:start+len(binary)] = binary
        assert vm.invoke("sods_translate", [start,len(binary)], trace=trace) == 0
        ptr = vm.invoke("sods_output_ptr", trace=trace)
        length = vm.invoke("sods_output_len", trace=trace)
    output = bytes(vm.memory[ptr:ptr+length])
    args.output.write_bytes(output)
    print(json.dumps({"start":start,"ptr":ptr,"n":length,
      "wasm":digest(output),"memory":digest(vm.memory),
      "max_frames":vm.max_active_frames,"max_slots":vm.max_allocated_registers,
      "grow":vm.op_counts["memory.grow"],"indirect":vm.op_counts["call_indirect"],
      "ops":vm.op_counts}, indent=2))

if __name__ == "__main__":
    main()
