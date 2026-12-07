"""Checked binary-to-register lowering of the import-free Sods translator pin.

The loader assigns each local and each statically known operand slot a frame
register. It is deliberately not an interpreter: operand-stack checking and
branch stack normalization happen here, never by searching or popping an
operand stack at execution. The op names and byte offsets are Wasm's.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
from hashlib import sha256
import json
from pathlib import Path
import sys

PAGE_BYTES = 65536
VT = {0x7F: "i32", 0x7E: "i64", 0x7D: "f32", 0x7C: "f64"}
HEADER = b"\x00asm\x01\x00\x00\x00"


class FrontendError(ValueError):
    pass


class Reader:
    def __init__(self, data: bytes, pos: int = 0, end: int | None = None):
        self.data = data
        self.pos = pos
        self.end = len(data) if end is None else end

    def bad(self, message: str):
        raise FrontendError(f"wasm byte 0x{self.pos:x}: {message}")

    def __bool__(self):
        return self.pos < self.end

    def byte(self) -> int:
        if not self:
            self.bad("unexpected end of binary")
        n = self.data[self.pos]
        self.pos += 1
        return n

    def slice(self, n: int) -> Reader:
        p = self.pos
        if p + n > self.end:
            self.bad("declared length exceeds its enclosing section")
        self.pos += n
        return Reader(self.data, p, self.pos)

    def take(self, n: int) -> bytes:
        r = self.slice(n)
        return r.data[r.pos:r.end]

    def leb(self, bits: int = 32, signed: bool = False) -> int:
        acc = 0
        for i in range((bits + 6) // 7):
            b = self.byte()
            acc |= (b & 0x7F) << (7 * i)
            if b < 0x80:
                if signed and b & 0x40:
                    acc -= 1 << (7 * (i + 1))
                lo, hi = (-(1 << (bits-1)), 1 << (bits-1)) if signed else (0, 1 << bits)
                if not lo <= acc < hi:
                    self.bad(f"value exceeds {'s' if signed else 'u'}{bits} LEB range")
                return acc
        self.bad(f"unterminated {'s' if signed else 'u'}{bits} LEB")

    def vec(self, read):
        return [read() for _ in range(self.leb())]

    def vt(self) -> str:
        v = self.byte()
        if v not in VT:
            self.bad(f"unsupported value type 0x{v:02x}")
        return VT[v]

    def name(self) -> str:
        try:
            return self.take(self.leb()).decode("utf-8")
        except UnicodeError:
            self.bad("invalid UTF-8 name")

    def done(self, part: str):
        if self:
            self.bad(f"unconsumed bytes in {part}")


# opcode -> (real mnemonic, signature). FP bindings are not integer substitutes.
NUMERIC = {}


def ops(start, width, names, nargs, result=None):
    for j, suffix in enumerate(names.split()):
        NUMERIC[start+j] = (width + "." + suffix, [width] * nargs, [result or width])


ops(0x45, "i32", "eqz", 1)
ops(0x46, "i32", "eq ne lt_s lt_u gt_s gt_u le_s le_u ge_s ge_u", 2)
ops(0x50, "i64", "eqz", 1, "i32")
ops(0x51, "i64", "eq ne lt_s lt_u gt_s gt_u le_s le_u ge_s ge_u", 2, "i32")
ops(0x5B, "f32", "eq ne lt gt le ge", 2, "i32")
ops(0x61, "f64", "eq ne lt gt le ge", 2, "i32")
unary = "clz ctz popcnt"
binary = "add sub mul div_s div_u rem_s rem_u and or xor shl shr_s shr_u rotl rotr"
ops(0x67, "i32", unary, 1)
ops(0x6A, "i32", binary, 2)
ops(0x79, "i64", unary, 1)
ops(0x7C, "i64", binary, 2)
fp_unary = "abs neg ceil floor trunc nearest sqrt"
fp_binary = "add sub mul div min max copysign"
ops(0x8B, "f32", fp_unary, 1)
ops(0x92, "f32", fp_binary, 2)
ops(0x99, "f64", fp_unary, 1)
ops(0xA0, "f64", fp_binary, 2)

for j, (to, mnemonic, source) in enumerate((
    ("i32", "wrap_i64", "i64"),
    ("i32", "trunc_f32_s", "f32"), ("i32", "trunc_f32_u", "f32"),
    ("i32", "trunc_f64_s", "f64"), ("i32", "trunc_f64_u", "f64"),
    ("i64", "extend_i32_s", "i32"), ("i64", "extend_i32_u", "i32"),
    ("i64", "trunc_f32_s", "f32"), ("i64", "trunc_f32_u", "f32"),
    ("i64", "trunc_f64_s", "f64"), ("i64", "trunc_f64_u", "f64"),
    ("f32", "convert_i32_s", "i32"), ("f32", "convert_i32_u", "i32"),
    ("f32", "convert_i64_s", "i64"), ("f32", "convert_i64_u", "i64"),
    ("f32", "demote_f64", "f64"),
    ("f64", "convert_i32_s", "i32"), ("f64", "convert_i32_u", "i32"),
    ("f64", "convert_i64_s", "i64"), ("f64", "convert_i64_u", "i64"),
    ("f64", "promote_f32", "f32"),
    ("i32", "reinterpret_f32", "f32"), ("i64", "reinterpret_f64", "f64"),
    ("f32", "reinterpret_i32", "i32"), ("f64", "reinterpret_i64", "i64"),
)):
    NUMERIC[0xA7 + j] = (to + "." + mnemonic, [source], [to])

SATURATING = [(to + ".trunc_sat_" + source + "_" + sign, [source], [to])
              for to in ("i32", "i64") for source in ("f32", "f64") for sign in ("s", "u")]
ops(0xC0, "i32", "extend8_s extend16_s", 1)
ops(0xC2, "i64", "extend8_s extend16_s extend32_s", 1)

# opcode -> (real mnemonic, value type, natural alignment exponent, store)
MEM = {
    0x28: ("i32.load", "i32", 2, False), 0x29: ("i64.load", "i64", 3, False),
    0x2A: ("f32.load", "f32", 2, False), 0x2B: ("f64.load", "f64", 3, False),
    0x2C: ("i32.load8_s", "i32", 0, False), 0x2D: ("i32.load8_u", "i32", 0, False),
    0x2E: ("i32.load16_s", "i32", 1, False), 0x2F: ("i32.load16_u", "i32", 1, False),
    0x30: ("i64.load8_s", "i64", 0, False), 0x31: ("i64.load8_u", "i64", 0, False),
    0x32: ("i64.load16_s", "i64", 1, False), 0x33: ("i64.load16_u", "i64", 1, False),
    0x34: ("i64.load32_s", "i64", 2, False), 0x35: ("i64.load32_u", "i64", 2, False),
    0x36: ("i32.store", "i32", 2, True), 0x37: ("i64.store", "i64", 3, True),
    0x38: ("f32.store", "f32", 2, True), 0x39: ("f64.store", "f64", 3, True),
    0x3A: ("i32.store8", "i32", 0, True), 0x3B: ("i32.store16", "i32", 1, True),
    0x3C: ("i64.store8", "i64", 0, True), 0x3D: ("i64.store16", "i64", 1, True),
    0x3E: ("i64.store32", "i64", 2, True),
}


def indexed(items, i: int, r: Reader, kind: str):
    if not 0 <= i < len(items):
        r.bad(f"unknown {kind} index {i}")
    return items[i]


@dataclass(slots=True)
class Frame:
    kind: str
    start: int
    height: int
    params: list[str]
    results: list[str]
    unreachable: bool = False
    otherwise: int = -1
    end: int = -1

    @property
    def label_types(self):
        return self.params if self.kind == "loop" else self.results


CONST = {"i32": 0x41, "i64": 0x42, "f32": 0x43, "f64": 0x44}


def literal(r: Reader, vt: str) -> int:
    bits = int(vt[1:])
    if vt[0] == "i":
        return r.leb(bits, signed=True)
    # Preserve NaN payloads, infinities and signed zero without host FP.
    return int.from_bytes(r.take(bits // 8), "little")


class Body:
    def __init__(self, r: Reader, mod: Module, type_index: int):
        self.r, self.mod = r, mod
        ty = mod.types[type_index]
        self.locals = list(ty["params"])
        for _ in range(r.leb()):
            n, tyname = r.leb(), r.vt()
            if len(self.locals) + n > 65536:
                r.bad("too many frame locals for this loader")
            self.locals.extend([tyname] * n)
        self.local_count = len(self.locals)
        self.stack = []
        self.max_depth = 0
        self.ctrl = [Frame("func", -1, 0, [], ty["results"])]
        self.code = []
        self.pending = []

    def pop(self, expected=None):
        f = self.ctrl[-1]
        if len(self.stack) == f.height and f.unreachable:
            return None, expected
        if len(self.stack) <= f.height:
            self.r.bad("operand stack underflow")
        actual = self.stack.pop()
        if expected is not None and actual is not None and expected != actual:
            self.r.bad(f"expected {expected} operand, got {actual}")
        return self.local_count + len(self.stack), actual or expected

    def popn(self, types):
        return [self.pop(t)[0] for t in reversed(types)][::-1]

    def push(self, types):
        low = self.local_count + len(self.stack)
        self.stack.extend(types)
        self.max_depth = max(len(self.stack), self.max_depth)
        return list(range(low, low + len(types)))

    def stop(self):
        f = self.ctrl[-1]
        del self.stack[f.height:]
        f.unreachable = True

    def finish_arm(self, f: Frame):
        self.popn(f.results)
        if len(self.stack) != f.height:
            self.r.bad(f"extra operands at end of {f.kind} arm")

    def blocktype(self):
        b = self.r.byte()
        if b == 0x40:
            return [], [], -64
        if b in VT:
            return [], [VT[b]], b - 128
        self.r.pos -= 1
        i = self.r.leb(33, signed=True)
        ty = indexed(self.mod.types, i, self.r, "block type")
        return ty["params"], ty["results"], i

    def label(self, depth: int) -> Frame:
        if depth >= len(self.ctrl):
            self.r.bad(f"unknown label depth {depth}")
        return self.ctrl[-1-depth]

    def emit(self, op, at, src=(), dst=(), imm=None):
        ins = {"op": op, "at": at, "src": list(src), "dst": list(dst)}
        if imm is not None:
            ins["imm"] = imm
        self.code.append(ins)
        return ins

    def edge(self, frame: Frame, source=(), mode="label"):
        first = self.local_count + frame.height
        return frame, [[d, s] for d, s in enumerate(source, first) if d != s], mode

    def resolve_edges(self):
        for ins, edges in self.pending:
            targets = []
            for frame, copies, mode in edges:
                if mode == "false":
                    ip = (frame.otherwise if frame.otherwise >= 0 else frame.end) + 1
                elif mode == "label" and frame.kind == "loop":
                    ip = frame.start + 1
                else:
                    ip = frame.end + 1
                targets.append([ip, copies])
            ins["target"] = targets

    def typed(self, op, at, params, results, imm=None):
        src = self.popn(params)
        self.emit(op, at, src, self.push(results), imm)

    def decode(self, type_index):
        r = self.r
        while self.ctrl:
            at = r.pos
            op = r.byte()
            if op in NUMERIC:
                name, params, results = NUMERIC[op]
                self.typed(name, at, params, results)
            elif op in MEM:
                name, vt, max_align, store = MEM[op]
                indexed(self.mod.memories, 0, r, "implicit memory")
                align, offset = r.leb(), r.leb()
                if align > max_align:
                    r.bad(f"{name} alignment exponent exceeds its access width")
                self.typed(name, at, ["i32", vt] if store else ["i32"],
                           [] if store else [vt], [align, offset])
            elif 0x41 <= op <= 0x44:
                vt = ("i32", "i64", "f32", "f64")[op - 0x41]
                self.emit(vt + ".const", at, dst=self.push([vt]), imm=literal(r, vt))
            elif op in (0x20, 0x21, 0x22):
                i = r.leb()
                vt = indexed(self.locals, i, r, "local")
                if op == 0x20:
                    self.emit("local.get", at, [i], self.push([vt]), i)
                else:
                    src, _ = self.pop(vt)
                    if op == 0x22:
                        self.push([vt])  # Its operand already occupies that slot.
                    self.emit("local.tee" if op == 0x22 else "local.set", at, [src], [i], i)
            elif op in (0x23, 0x24):
                i = r.leb()
                g = indexed(self.mod.globals, i, r, "global")
                if op == 0x24 and not g["mutable"]:
                    r.bad("global.set of an immutable global")
                vt = g["type"]
                self.typed("global.get" if op == 0x23 else "global.set", at,
                           [] if op == 0x23 else [vt], [vt] if op == 0x23 else [], i)
            elif op in (0x02, 0x03, 0x04):
                params, results, imm = self.blocktype()
                src = [self.pop("i32")[0]] if op == 0x04 else []
                self.popn(params)
                name = ("block", "loop", "if")[op-2]
                f = Frame(name, len(self.code), len(self.stack), params, results)
                self.ctrl.append(f)
                self.push(params)
                ins = self.emit(name, at, src, imm=imm)
                if op == 0x04:
                    self.pending.append((ins, [self.edge(f, mode="false")]))
            elif op == 0x05:
                f = self.ctrl[-1]
                if f.kind != "if" or f.otherwise >= 0:
                    r.bad("else without a matching if arm")
                self.finish_arm(f)
                f.otherwise = len(self.code)
                f.unreachable = False
                self.push(f.params)
                ins = self.emit("else", at)
                self.pending.append((ins, [self.edge(f)]))
            elif op == 0x0B:
                f = self.ctrl[-1]
                self.finish_arm(f)
                if f.kind == "if" and f.otherwise < 0 and f.params != f.results:
                    r.bad("if without else must preserve its branch parameter types")
                self.ctrl.pop()
                f.end = len(self.code)
                self.push(f.results)
                self.emit("end", at)
            elif op in (0x0C, 0x0D, 0x0E, 0x0F):
                if op == 0x0F:
                    depths, labels = None, [self.ctrl[0]]
                else:
                    depths = r.vec(r.leb) + [r.leb()] if op == 0x0E else [r.leb()]
                    labels = [self.label(d) for d in depths]
                conditional = op in (0x0D, 0x0E)
                src = [self.pop("i32")[0]] if conditional else []
                types = labels[-1].label_types
                if any(f.label_types != types for f in labels):
                    r.bad("br_table has differently typed target labels")
                values = self.popn(types)
                name = ("br", "br_if", "br_table", "return")[op-0x0C]
                imm = depths if op == 0x0E else (None if depths is None else depths[0])
                ins = self.emit(name, at, src, imm=imm)
                self.pending.append((ins, [self.edge(f, values) for f in labels]))
                if op == 0x0D:
                    self.push(types)
                else:
                    self.stop()
            elif op == 0x10:
                i = r.leb()
                callee = indexed(self.mod.function_types, i, r, "function")
                ty = self.mod.types[callee]
                self.typed("call", at, ty["params"], ty["results"], i)
            elif op == 0x11:
                type_index_, table_index = r.leb(), r.leb()
                ty = indexed(self.mod.types, type_index_, r, "call_indirect type")
                indexed(self.mod.tables, table_index, r, "call_indirect table")
                self.typed("call_indirect", at, ty["params"] + ["i32"], ty["results"],
                           [type_index_, table_index])
            elif op == 0x1A:
                self.emit("drop", at, [self.pop()[0]])
            elif op in (0x1B, 0x1C):
                imm = None
                if op == 0x1C:
                    imm = r.vec(r.vt)
                    if len(imm) != 1:
                        r.bad("typed select requires exactly one value type")
                cond, _ = self.pop("i32")
                b, type_b = self.pop(imm[0] if imm else None)
                a, type_a = self.pop(type_b)
                self.emit("select", at, [a, b, cond], self.push([type_a or type_b]), imm)
            elif op in (0x3F, 0x40):
                memory = r.leb()
                indexed(self.mod.memories, memory, r, "memory")
                self.typed("memory.size" if op == 0x3F else "memory.grow", at,
                           [] if op == 0x3F else ["i32"], ["i32"], memory)
            elif op == 0xFC:
                sub = r.leb()
                if sub < len(SATURATING):
                    name, params, results = SATURATING[sub]
                    self.typed(name, at, params, results)
                    continue
                if sub not in (10, 11):
                    r.bad(f"unsupported 0xfc subopcode {sub}")
                memidx = [r.leb(), r.leb()] if sub == 10 else [r.leb()]
                for i in memidx:
                    indexed(self.mod.memories, i, r, "bulk memory")
                self.typed("memory.copy" if sub == 10 else "memory.fill", at,
                           ["i32", "i32", "i32"], [], memidx)
            elif op in (0x00, 0x01):
                self.emit("unreachable" if op == 0x00 else "nop", at)
                if op == 0x00:
                    self.stop()
            else:
                r.bad(f"unsupported opcode 0x{op:02x}")
        r.done("function body")
        self.resolve_edges()
        return {"type": type_index, "locals": self.locals,
                "register_count": self.local_count + self.max_depth, "code": self.code}


class Module:
    def __init__(self):
        self.types = []
        self.function_types = []
        self.memories = []
        self.tables = []
        self.elements = []
        self.globals = []
        self.exports = {}
        self.functions = []
        self.data = []

    def read_types(self, r: Reader):
        for _ in range(r.leb()):
            if r.byte() != 0x60:
                r.bad("expected a function type")
            params, results = r.vec(r.vt), r.vec(r.vt)
            if len(results) > 1:
                r.bad("multiple function results are outside this profile")
            self.types.append({"params": params, "results": results})

    def read_functions(self, r: Reader):
        self.function_types = r.vec(r.leb)
        for t in self.function_types:
            indexed(self.types, t, r, "type")

    def read_tables(self, r: Reader):
        for _ in range(r.leb()):
            if r.byte() != 0x70:
                r.bad("expected a funcref table")
            flags = r.byte()
            if flags not in (0, 1):
                r.bad("expected table32 limits")
            low, high = r.leb(), r.leb() if flags == 1 else None
            if high is not None and high < low:
                r.bad("table maximum is below its minimum")
            if low > 1 << 20:
                r.bad("initial table exceeds this loader's resource cap")
            self.tables.append({"type": "funcref", "min": low, "max": high,
                                "entries": [None] * low})

    def read_elements(self, r: Reader):
        for _ in range(r.leb()):
            flags = r.leb()
            if flags not in (0, 2):
                r.bad("only active funcref function-index element segments are supported")
            i = r.leb() if flags == 2 else 0
            table = indexed(self.tables, i, r, "element table")
            offset = self.expr(r, "i32") & 0xffff_ffff
            if flags == 2 and r.byte() != 0:
                r.bad("expected funcref legacy element kind")
            funcs = r.vec(r.leb)
            for f in funcs:
                indexed(self.function_types, f, r, "element function")
            if offset + len(funcs) > table["min"]:
                r.bad("element initializer exceeds the initial table")
            table["entries"][offset:offset + len(funcs)] = funcs
            self.elements.append({"table": i, "offset": offset, "functions": funcs})

    def read_memory(self, r: Reader):
        count = r.leb()
        if count > 1:
            r.bad("only a single defined memory32 is supported")
        for _ in range(count):
            flags = r.byte()
            if flags not in (0, 1):
                r.bad("shared or 64-bit memory is outside this profile")
            low, high = r.leb(), r.leb() if flags == 1 else None
            if low > 65536 or (high is not None and not low <= high <= 65536):
                r.bad("invalid WebAssembly memory32 limits")
            self.memories.append({"min": low, "max": high})

    def expr(self, r: Reader, vt: str) -> int:
        if r.byte() != CONST[vt]:
            r.bad(f"expected a constant {vt} initializer")
        value = literal(r, vt)
        if r.byte() != 0x0B:
            r.bad("constant initializer must end")
        return value

    def read_globals(self, r: Reader):
        for _ in range(r.leb()):
            vt, mut = r.vt(), r.byte()
            if mut not in (0, 1):
                r.bad("invalid global mutability")
            self.globals.append({"type": vt, "mutable": bool(mut), "value": self.expr(r, vt)})

    def read_exports(self, r: Reader):
        kinds = {0: ("func", self.function_types), 1: ("table", self.tables),
                 2: ("memory", self.memories), 3: ("global", self.globals)}
        for _ in range(r.leb()):
            name, kind, i = r.name(), r.byte(), r.leb()
            if name in self.exports:
                r.bad(f"duplicate export {name!r}")
            if kind not in kinds:
                r.bad("unsupported export kind")
            label, items = kinds[kind]
            indexed(items, i, r, label + " export")
            self.exports[name] = {"kind": label, "index": i}

    def read_code(self, r: Reader):
        if r.leb() != len(self.function_types):
            r.bad("function and code section disagree on body count")
        for i, t in enumerate(self.function_types):
            body = r.slice(r.leb())
            try:
                function = Body(body, self, t).decode(t)
            except FrontendError as exc:
                raise FrontendError(f"function {i}: {exc}") from exc
            self.functions.append(function)

    def read_data(self, r: Reader):
        for _ in range(r.leb()):
            flags = r.leb()
            if flags not in (0, 2):
                r.bad("only active data segments are supported")
            i = r.leb() if flags == 2 else 0
            mem = indexed(self.memories, i, r, "active data memory")
            offset = self.expr(r, "i32") & 0xffffffff
            data = r.take(r.leb())
            if offset + len(data) > mem["min"] * PAGE_BYTES:
                r.bad("active data initializer exceeds the initial memory")
            self.data.append({"memory": i, "offset": offset, "hex": data.hex()})

    def decode(self, wasm: bytes):
        r = Reader(wasm)
        if r.take(len(HEADER)) != HEADER:
            r.bad("expected a standard WebAssembly v1 binary")
        handlers = {1: self.read_types, 3: self.read_functions, 4: self.read_tables,
                    5: self.read_memory, 6: self.read_globals, 7: self.read_exports,
                    9: self.read_elements, 10: self.read_code, 11: self.read_data}
        last = 0
        while r:
            sid = r.byte()
            s = r.slice(r.leb())
            if sid == 0:
                s.name()  # Custom payload has no effect on the executable.
                continue
            if sid not in handlers:
                r.bad(f"unsupported standard section {sid}")
            if sid <= last:
                r.bad("duplicate or out-of-order standard section")
            last = sid
            handlers[sid](s)
            s.done(f"section {sid}")
        if len(self.functions) != len(self.function_types):
            r.bad("missing function bodies")
        return {"schema": "wasmcpu-registers-v1", "sha256": sha256(wasm).hexdigest(),
                "types": self.types, "memories": self.memories, "globals": self.globals,
                "tables": self.tables, "elements": self.elements,
                "exports": self.exports, "data": self.data, "functions": self.functions}


def decode(wasm: bytes):
    """Return the checked register IR for a byte-for-byte standard Wasm module."""
    return Module().decode(wasm)


def load(path: str | Path):
    return decode(Path(path).read_bytes())


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("wasm", type=Path)
    p.add_argument("json", type=Path, nargs="?")
    args = p.parse_args()
    try:
        ir = load(args.wasm)
        if args.json is None:
            json.dump(ir, sys.stdout, separators=(",", ":"))
            print()
        else:
            with args.json.open("w", encoding="utf-8") as out:
                json.dump(ir, out, separators=(",", ":"))
                out.write("\n")
    except (FrontendError, OSError) as err:
        p.exit(1, f"{err}\n")


if __name__ == "__main__":
    main()
