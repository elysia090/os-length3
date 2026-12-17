interface Operation {
  op: number; operand: number; offset: number;
  immediate?: number; memoryOffset?: number;
}
// The module has already passed WebAssembly compilation. Decode instruction
// boundaries, not byte substrings: br_table's opcode also occurs in immediates.
import assert from "node:assert/strict";

export function instructions(wasm: Uint8Array) {
  let p = 8;
  const u32 = () => {
    let n = 0, scale = 1, b;
    do { b = wasm[p++]; n += (b & 127) * scale; scale *= 128; } while (b & 128);
    return n;
  };
  while (p < wasm.length) {
    const section = wasm[p++], size = u32(), end = p + size;
    if (section !== 10) { p = end; continue; }
    assert.equal(u32(), 1, "one defined function");
    const bodySize = u32(), bodyEnd = p + bodySize;
    assert.equal(bodyEnd, end);
    const groups = u32();
    for (let i = 0; i < groups; ++i) { u32(); ++p; } // Locals have no runtime instructions.
    const start = p, tables: number[] = [], operations: Operation[] = [];
    while (p < end) {
      const op = wasm[p++];
      const instruction: Operation={op, operand: wasm[p], offset: p - 1};
      operations.push(instruction);
      if ([0x02, 0x03, 0x04].includes(op)) { assert.equal(wasm[p++], 0x40); continue; }
      if (op === 0x0e) {
        const count = u32(); tables.push(count);
        for (let i = 0; i <= count; ++i) u32();
      } else if ([0x0c, 0x0d, 0x10, 0x20, 0x21, 0x22].includes(op)) instruction.immediate=u32();
      else if (op >= 0x28 && op <= 0x3e) { u32(); instruction.memoryOffset=u32(); } // align, offset
      else if (op === 0x41 || op === 0x42) { while (wasm[p++] & 128) {} } // signed LEB
      else assert.ok([0x00, 0x05, 0x0b, 0x0f, 0x1b].includes(op) || (op >= 0x45 && op <= 0xc4),
                     "unhandled opcode 0x" + op.toString(16));
    }
    assert.equal(p, end);
    return { body: wasm.subarray(start, end), tables, operations };
  }
  assert.fail("no code section");
}

export function checkShape(wasm: Uint8Array, readsMemory: boolean) {
  const { body, tables } = instructions(wasm);
  assert.deepEqual(tables, readsMemory ? [9] : [], "generic nine-way dispatch or fused loop");
  if (!readsMemory) {
    // local.get budget; i32.eqz; if; i32.const 0; return; end.
    // On budget zero there is no reachable frame read, memory write or call.
    // A last-RIP canary alone would only detect writes, not reads.
    assert.deepEqual([...body.subarray(0, 9)], [0x20, 1, 0x45, 4, 0x40, 0x41, 0, 0x0f, 0x0b]);
  }
}

export function checkCutShape(wasm: Uint8Array, payload: number) {
  checkShape(wasm, false);
  const { operations } = instructions(wasm);
  // The payload ADDs appear once for whole laps and once for exact
  // cuts. The latter share a flag publisher, not a prefix per grant size.
  const adds = operations.filter(({op},i) => op === 0x7c &&
    operations[i-1]?.op === 0x20 && operations[i-2]?.op === 0x20 &&
    operations[i+1]?.op === 0x21);
  assert.equal(adds.length,2*payload);
  assert.equal(operations.filter(i => i.op === 0x03).length,2);
}
