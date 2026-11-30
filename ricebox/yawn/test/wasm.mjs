/** Shared by the Node and Chrome fixture runners; not a public data format. */
export async function verify(bytes, cases) {
    const { instance } = await WebAssembly.instantiate(bytes);
    const { memory, __heap_base, yawn_index, yawn_gain } = instance.exports;
    const origin = Number(__heap_base.value);
    let queries = 0;
    let invalid = 0;
    let nonzero = 0;
    let digest = 0n;
    for (const c of cases) {
        const count = c.nodes.length;
        const caps = origin + 24 * count;
        const parents = caps + 8 * count;
        const endpoint = Math.ceil((parents + count) / 8) * 8;
        const needed = endpoint + 8 - memory.buffer.byteLength;
        if (needed > 0) memory.grow(Math.ceil(needed / 65536));
        const data = new DataView(memory.buffer);
        for (const [i, [weight, l, r, op]] of c.nodes.entries()) {
            const offset = origin + 24 * i;
            data.setBigUint64(offset, BigInt(weight), true);
            data.setUint32(offset + 8, l, true);
            data.setUint32(offset + 12, r, true);
            data.setUint32(offset + 16, op, true);
        }
        const ok = yawn_index(origin, count, caps, parents, endpoint);
        if (c.invalid) {
            if (ok) throw Error("Malformed tree accepted");
            invalid++;
            continue;
        }
        if (!ok || data.getBigUint64(endpoint, true) !== BigInt(c.endpoint)) {
            throw Error("Bad index or endpoint");
        }
        for (const [leaf, d, expected] of c.queries) {
            const gain = BigInt.asUintN(64, yawn_gain(caps + 8 * leaf, BigInt(d)));
            if (gain !== BigInt(expected)) throw Error("Incorrect gain");
            queries++;
            if (gain > 0) nonzero++;
            digest = BigInt.asUintN(64, 17n * digest + gain);
        }
    }
    return { cases: cases.length, queries, invalid, nonzero, resultHash: digest.toString(16) };
}
