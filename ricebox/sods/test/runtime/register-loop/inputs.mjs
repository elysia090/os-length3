// Inputs and observable layout shared by the two independent runners.
export const entry = 0x500000n, dataAddress = 0x700000n, previousPc = 0x1bada55n;
export const conditions = "o no b ae e ne be a s ns p np l ge le g".split(" ");
export const cases = [...conditions, "memory"];
export const maxBudget = 28, recordBytes = 152;
const max = (1n << 64n) - 1n, sign = 1n << 63n;
const operands = [[0n, 0n], [1n, 0n], [0n, 1n], [sign - 1n, max],
                  [sign, 1n], [16n, 1n], [128n, 1n], [0x42n, 0x40n],
                  // CMP: unsigned borrow and the sign of the result must
                  // differ in both directions (JB and JS are not aliases).
                  [max, 0n], [0n, max]];
const values = [0n, max, 15n, sign, 0x10n, 0x5555n, sign - 1n, max - 1n];

export function seeds(readsMemory) {
  return operands.map(([a, b], i) => {
    const words = Array.from({length: 16}, (_, n) => BigInt.asUintN(64, 0x13579bdf2468ace1n * BigInt(n + i + 1)));
    for (const [reg, delta] of [[0, 0], [2, 1], [3, 2], [7, 3], [8, 4], [9, 5], [10, 6], [11, 7]]) {
      words[reg] = values[(i + delta) % values.length];
    }
    words[4] = 0x601000n; // Writable end of the native oracle's private stack.
    words[12] = a; words[13] = b;
    if (readsMemory) words[6] = dataAddress;
    words.push(i % 2 ? 0xad7n : 0x202n);
    const bytes = Buffer.alloc(136);
    words.forEach((v, n) => bytes.writeBigUInt64LE(v, 8 * n));
    return bytes;
  });
}

export function result(record, retired) {
  const bytes = Buffer.alloc(recordBytes + 8);
  bytes.set(record); bytes.writeBigUInt64LE(BigInt(retired), recordBytes);
  return bytes;
}
