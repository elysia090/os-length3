// Minimal JS host adapter for the 4-layer pure-Wasm engine (Tier-0 + PIC Tier-1 Hot-Loop Cache).
// Zero x86 semantics, zero legacy fallback.

const encoder = new TextEncoder();
const dedicatedWorker = typeof DedicatedWorkerGlobalScope !== "undefined" &&
    globalThis instanceof DedicatedWorkerGlobalScope;

export async function openProto(rulesBytes, runnerBytes) {
    const [rulesMod, runnerMod] = await Promise.all([
        WebAssembly.compile(rulesBytes),
        WebAssembly.compile(runnerBytes),
    ]);
    return { rulesMod, runnerMod };
}

export async function admitElf(engine, elfBytes) {
    const bytes = elfBytes instanceof Uint8Array ? elfBytes : new Uint8Array(elfBytes);
    const rulesInst = await WebAssembly.instantiate(engine.rulesMod);
    const R = rulesInst.exports;
    const ptr = R.elfAlloc(bytes.byteLength);
    if (!ptr) throw new Error("rules.elfAlloc failed");
    new Uint8Array(R.memory.buffer, ptr, bytes.byteLength).set(bytes);
    if (!R.elfAdmit()) throw new Error("rules.elfAdmit rejected ELF");
    // Layer 1 shared PIC hot-loop Wasm module cache (bias-independent & owner-independent!)
    return { engine, rulesInst, R, loopMods: new Map(), loopModCompiles: 0, loopModHits: 0 };
}

function applyNamespace(M, files) {
    if (!files || !files.length) return;
    const pathBufPtr = M.nsPathBuf();
    for (const entry of files) {
        const pathBytes = encoder.encode(entry.path);
        new Uint8Array(M.memory.buffer, pathBufPtr, pathBytes.length).set(pathBytes);
        let kind, size, closed = 0;
        if (entry.bytes !== undefined) {
            kind = 3;
            const data = entry.bytes instanceof Uint8Array ? entry.bytes : Uint8Array.from(entry.bytes);
            size = data.length;
            const dst = M.nsPayloadBuf(size);
            if (!dst && size > 0) throw new Error(`nsPayloadBuf failed for ${entry.path}`);
            if (size > 0) new Uint8Array(M.memory.buffer, dst, size).set(data);
        } else if (entry.size !== undefined) {
            kind = 4;
            size = entry.size;
        } else {
            kind = 1;
            size = 0;
            closed = entry.complete ? 1 : 0;
        }
        const mode = entry.mode ?? (kind === 1 ? 0o755 : 0o644);
        const uid = entry.uid ?? 0;
        const gid = entry.gid ?? 0;
        if (!M.nsAdd(pathBytes.length, kind, size, mode, uid, gid, closed)) {
            throw new Error(`nsAdd failed for ${entry.path}`);
        }
    }
}

function bytesToKey(u8) {
    let s = "";
    for (let i = 0; i < u8.length; ++i) s += String.fromCharCode(u8[i]);
    return s;
}

export async function runProto(image, writeFn, opts = {}) {
    const {
        argv = ["guest"],
        env = [],
        files = [],
        loadBias,
        randomBytes = new Uint8Array(16),
        realtimeMilliseconds = () => Date.now(),
        budget = 0,
        onSlice = null,
    } = opts;

    const R = image.R;
    let runnerMem = null;

    const runnerInst = await WebAssembly.instantiate(image.engine.runnerMod, {
        rules: R,
        io: {
            write(fd, offset, size) {
                const view = new Uint8Array(runnerMem.buffer, offset, size);
                const res = writeFn(fd, view.slice());
                return typeof res === "number" ? res : size;
            },
            realtime() {
                return BigInt(Math.trunc(realtimeMilliseconds()));
            },
        },
    });
    const M = runnerInst.exports;
    runnerMem = M.memory;

    applyNamespace(M, files);

    const explicitBias = loadBias !== undefined ? 1 : 0;
    const biasVal = loadBias !== undefined ? BigInt(loadBias) : 0n;
    if (!M.initProcess(biasVal, explicitBias)) {
        throw new Error(`initProcess failed (bias=${biasVal}, explicit=${explicitBias})`);
    }
    // Bulk copy immutable PT_LOAD file bytes from Layer 1 RuleStore to this Runner's private memory
    const segCount = R.elfSegCount();
    const srcBase = R.elfSrcBase();
    const srcMem = new Uint8Array(R.memory.buffer);
    const dstMem = new Uint8Array(M.memory.buffer);
    for (let i = 0; i < segCount; ++i) {
        const fsz = R.elfSegFilesz(i);
        if (fsz > 0) {
            const soff = srcBase + R.elfSegSrcOff(i);
            dstMem.set(srcMem.subarray(soff, soff + fsz), M.segPhys(i));
        }
    }
    // Theorem C2: Bulk copy bias-independent Layer 1 rel_disp graph (if populated by prior runs).
    // Each Runner keeps its own private auth_page_bits (initialized to 0) and private jit_slots!
    const relCount = R.relDispCount();
    if (relCount > 0) {
        const rDispPtr = R.relDispPtr();
        const rHtPtr = R.relHtPtr();
        const dDispPtr = M.dispPtr();
        const dHtPtr = M.dispHtPtr();
        dstMem.set(srcMem.subarray(rDispPtr, rDispPtr + (relCount + 1) * 32), dDispPtr);
        dstMem.set(srcMem.subarray(rHtPtr, rHtPtr + 131072 * 2), dHtPtr);
        M.syncRelDisp(relCount);
    }

    const encoded = [...argv, ...env].map((s) => encoder.encode(s));
    const totalStrBytes = encoded.reduce((a, b) => a + b.length + 1, 0);
    const lenPtr = M.lengthsPtr();
    const lenView = new Uint32Array(M.memory.buffer, lenPtr, encoded.length);
    for (let i = 0; i < encoded.length; ++i) lenView[i] = encoded[i].length;

    const strPtr = M.stringsPtr(totalStrBytes);
    if (!strPtr) throw new Error("stringsPtr failed");
    const memU8 = new Uint8Array(M.memory.buffer);
    let cur = strPtr;
    for (const b of encoded) {
        memU8.set(b, cur);
        memU8[cur + b.length] = 0;
        cur += b.length + 1;
    }

    const rb = randomBytes instanceof Uint8Array ? randomBytes : Uint8Array.from(randomBytes);
    const dv = new DataView(rb.buffer, rb.byteOffset, 16);
    const randLo = dv.getBigUint64(0, true);
    const randHi = dv.getBigUint64(8, true);

    if (!M.setupEntry(argv.length, env.length, totalStrBytes, randLo, randHi)) {
        throw new Error("setupEntry failed");
    }

    const jitImports = { e: { m: M.memory, r: M.jitRead, w: M.jitWrite } };
    let nextBudget = budget >>> 0;
    let stopCode;
    for (;;) {
        stopCode = M.execRun(nextBudget);
        if (stopCode === 6) { // STOP_COMPILE_LOOP: bind PIC hot-loop Wasm module into Runner table
            const klen = M.jitKeyLen();
            const key = bytesToKey(new Uint8Array(M.memory.buffer, M.jitKeyPtr(), klen));
            let mod = image.loopMods.get(key);
            if (!mod) {
                const wbytes = new Uint8Array(M.memory.buffer, M.jitWasmPtr(), M.jitWasmLen()).slice();
                mod = dedicatedWorker && wbytes.length <= 4096
                    ? new WebAssembly.Module(wbytes)
                    : await WebAssembly.compile(wbytes);
                image.loopMods.set(key, mod);
                ++image.loopModCompiles;
            } else {
                ++image.loopModHits;
            }
            const inst = new WebAssembly.Instance(mod, jitImports);
            const slot = M.__indirect_function_table.grow(1, inst.exports.f);
            M.jitBind(M.jitHeaderDisp(), slot);
            if (budget) {
                nextBudget = M.remainingBudget();
                if (nextBudget === 0) {
                    if (onSlice) await onSlice(M);
                    nextBudget = budget >>> 0;
                }
            }
            continue;
        }
        if (stopCode !== 1) break; // 1 == STOP_BUDGET
        if (onSlice) await onSlice(M);
        nextBudget = budget >>> 0;
    }

    // Theorem C2: Batch-sync newly discovered bias-independent direct edges back to Layer 1 rel_disp
    // ONCE at process exit (0 cross-instance edge-link calls during execution, 0 work on warm/reloc runs!).
    if (M.statsDispMisses() > 0n) {
        const n = R.relDispCount();
        const rU16 = new Uint16Array(R.memory.buffer, R.relDispPtr(), (n + 1) * 16);
        const dU16 = new Uint16Array(M.memory.buffer, M.dispPtr(), (n + 1) * 16);
        for (let i = 1; i <= n; ++i) {
            const b = i << 4;
            const nd = dU16[b + 12];
            if (nd && !rU16[b + 12]) rU16[b + 12] = nd;
            if ((rU16[b + 2] & 4) && dU16[b + 13] && !rU16[b + 13]) {
                rU16[b + 13] = dU16[b + 13];
            }
        }
    }

    return {
        stopCode,
        exitStatus: M.exitStatus(),
        faultVec: M.faultVec(),
        faultCr2: M.faultCr2(),
        faultRip: M.faultRip(),
        pc: M.getPc(),
        stats: {
            retired: Number(M.statsRetired()),
            dispHits: Number(M.statsDispHits()),
            dispMisses: Number(M.statsDispMisses()),
            vAuth: Number(M.statsVAuth()),
            bPlace: Number(M.statsBPlace()),
            uFault: Number(M.statsUFault()),
            syscalls: Number(M.statsSyscalls()),
            dispCount: M.statsDispCount(),
            jitBound: Number(M.statsJitCompiles()),
            jitEntries: Number(M.statsJitEntries()),
            jitModCompiles: image.loopModCompiles,
            jitModHits: image.loopModHits,
            bRead: Number(R.statsBRead()),
            dRule: Number(R.statsDRule()),
            ruleHits: Number(R.statsRuleHits()),
            srcHits: Number(R.statsSrcHits()),
            ruleCount: R.statsRuleCount(),
        },
    };
}
