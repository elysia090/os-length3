"""Encode a validated register IR into immutable ROMs. No guest execution."""
from __future__ import annotations
import struct
import sys
from pathlib import Path
from frontend import load, NUMERIC, MEM

# The same frame-layout pass serves both standalone image builders.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from frame_init import layout
from frame_copies import ELIDED_COPY, lower_functions

ELIDED = {"block", "loop", "end", "drop", ELIDED_COPY}
OP = {m[0]: op for op, m in NUMERIC.items()} | {m[0]: op for op, m in MEM.items()} | {
    "unreachable": 0, "nop": 1, "if": 4, "else": 5, "br": 12, "br_if": 13,
    "br_table": 14, "return": 15, "call": 16, "select": 27,
    "local.get": 32, "local.set": 33, "local.tee": 34, "global.get": 35, "global.set": 36,
    "memory.size": 63, "memory.grow": 64, "i32.const": 65, "i64.const": 66,
    "memory.copy": 0xfc, "memory.fill": 0xfc,
}
ASSEMBLED_RETURN = 0xff
PIN = "866a98fb650e78fceb3292a567ac17ef69b74a7c1b6feaef01ef441c629589b7"


def packed(fields):
    """Concatenate named fixed-width little-to-big bit fields."""
    q, n = 0, 0
    for val, bits in fields:
        if not 0 <= val < (1 << bits):
            raise ValueError(f"field {val} does not fit in {bits} bits")
        q |= val << n
        n += bits
    return q


def instruction(op, src, dst, ext=0, imm=0):
    if len(src) > 3 or len(dst) > 1:
        raise ValueError("internal instruction record is not scalar")
    s = list(src) + [0] * (3-len(src))
    return packed([(imm & ((1<<64)-1),64),(ext,8), (s[2],7), (s[1],7),
                   (s[0],7), (dst[0] if dst else 0,7), (len(src),2), (op,8)])


def metadata(entry, nargs, zero_end, frame, bindings):
    return packed([(entry,20),(nargs,4),(zero_end,7),(frame,7)] +
                  [(j,7) for j in bindings])


def build(mod):
    if mod["sha256"] != PIN:
        raise ValueError("this witness only admits the pinned existing Cozaic module")
    if mod["memories"] != [{"min":76,"max":None}] or mod["globals"] != [
        {"type":"i32","mutable":True,"value":262144}]:
        raise ValueError("static resources differ from the sealed image")
    funcs, elided_copies = lower_functions(mod)
    plans = [layout(f["code"], len(mod["types"][f["type"]]["params"]), len(f["locals"]))
             for f in funcs]
    pc, addresses = 0, []
    for f in funcs:
        locations = []
        for i in f["code"]:
            locations.append(pc)
            pc += i["op"] not in ELIDED
        locations.append(pc)
        pc += 1  # function end returns values in typed result slots.
        addresses.append(locations)
    code, meta, offsets = [], [], []
    for i, f in enumerate(funcs):
        for ins in f["code"]:
            name, src, dst = (ins[k] for k in ("op", "src", "dst"))
            if name in ELIDED:
                continue
            src, dst = plans[i].remap(src), plans[i].remap(dst)
            op, ext, imm = OP[name], 0, 0
            if "target" in ins:
                targets = ins["target"]
                if any(copies for _,copies in targets):
                    raise ValueError("this bounded backend has no nonempty join moves")
                if name == "br_table":
                    imm = len(meta) | ((len(targets)-1) << 20)
                    meta.extend(addresses[i][t] for t,_ in targets)
                else:
                    imm = addresses[i][targets[0][0]]
            elif name == "call":
                callee = ins["imm"]
                g = funcs[callee]
                imm = len(meta)
                meta.append(metadata(addresses[callee][0],len(src),plans[callee].zero_end,
                                     g["register_count"],src))
                src = []  # dynamic argument transfers consume the bindings in the metadata.
            elif op in MEM:
                _,kind,log,store = MEM[op]
                ext = log | (name.endswith("_s") << 2) | ((kind == "i64") << 3) | (store << 4)
                imm = ins["imm"][1]
            elif name in ("i32.const","i64.const"):
                imm = ins["imm"]
            elif name == "memory.fill":
                ext = 1
            code.append(instruction(op,src,dst,ext,imm))
            offsets.append(ins["at"])
        result = bool(mod["types"][f["type"]]["results"])
        code.append(instruction(ASSEMBLED_RETURN,[len(f["locals"])] if result else [],[]))
        offsets.append(0)
    exports = []
    for exp in ("compiler_input","compiler_output","compiler_run"):
        i = mod["exports"][exp]["index"]
        f = funcs[i]
        typ = mod["types"][f["type"]]
        assert typ["results"] == ["i32"] and typ["params"] in ([],["i32"])
        exports.append(metadata(addresses[i][0],len(typ["params"]),plans[i].zero_end,
                                f["register_count"],[]))
    data = bytearray(76 * 65536)
    for seg in mod["data"]:
        raw = bytes.fromhex(seg["hex"])
        data[seg["offset"]:seg["offset"]+len(raw)] = raw
    return code, meta, exports, offsets, data, elided_copies


def hexwrite(path, values, digits):
    with path.open("w") as file:
        for value in values:
            file.write(f"{value:0{digits}x}\n")


def write_image(wasm, source, output):
    output = Path(output)
    output.mkdir(parents=True,exist_ok=True)
    code, meta, exports, offsets, data, elided_copies = build(load(wasm))
    hexwrite(output/"ops.hex",code,28)
    hexwrite(output/"meta.hex",meta,26)
    hexwrite(output/"entries.hex",exports,26)
    hexwrite(output/"offsets.hex",offsets,8)
    hexwrite(output/"elided-copies.hex",sorted(elided_copies),8)
    hexwrite(output/"memory.hex",(x[0] for x in struct.iter_unpack("<Q",data)),16)
    raw = Path(source).read_bytes()
    hexwrite(output/"source.hex",raw,2)
    hexwrite(output/"counts.hex",(len(code),len(meta),len(raw)),8)
    print(f"static ROM: {len(code)} instructions, {len(meta)} cold metadata records")


if __name__ == "__main__":
    write_image(*sys.argv[1:])
