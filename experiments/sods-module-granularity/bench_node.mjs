import { BUILD, fixture } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";
import { open as openSods, run as runSods } from "../../ricebox/sods/src/index.mjs";
import { openProto, admitElf, runProto } from "./host.mjs";


const sodsWasm = readFileSync(fixture("SODS_BASELINE_WASM"));
const rulesWasm = readFileSync(`${BUILD}/rules.wasm`);
const runnerWasm = readFileSync(`${BUILD}/runner.wasm`);

const busyboxPath = fixture("SODS_BUSYBOX_ELF");
const bashPath = fixture("SODS_BASH_ELF");
const hotLoopPath = `${BUILD}/hot_loop.elf`;
const coldIndPath = `${BUILD}/cold_indirect.elf`;

const busyboxElf = readFileSync(busyboxPath);
const bashElf = readFileSync(bashPath);
const hotLoopElf = readFileSync(hotLoopPath);
const coldIndElf = readFileSync(coldIndPath);
const bashFiles = JSON.parse(readFileSync(fixture("SODS_GRANTS_JSON"), "utf8")).map(
    (e) => (e.bytes !== undefined ? { ...e, bytes: Uint8Array.from(e.bytes) } : e)
);

function median(arr) {
    const s = [...arr].sort((a, b) => a - b);
    return s[Math.floor(s.length / 2)];
}

async function benchSods(elf, argv, opts = {}, trials = 3) {
    const prepMs = [], coldMs = [], warmMs = [];
    let lastOut, lastErr, lastCode, lastStats;
    for (let t = 0; t < trials; ++t) {
        const translate = await openSods(sodsWasm);
        const t0 = performance.now();
        const prog = translate(elf, opts.files ? { files: opts.files } : {});
        const t1 = performance.now();
        prepMs.push(t1 - t0);

        // Cold run
        const cOut = [], cErr = [];
        const c0 = performance.now();
        const cCode = await runSods(prog, (fd, b) => { (fd === 1 ? cOut : cErr).push(Buffer.from(b)); return b.length; }, {
            argv, env: opts.env ?? [],
            realtimeMilliseconds: () => 1700000000000,
        });
        const c1 = performance.now();
        coldMs.push(c1 - c0);

        // Warm run (same translated Image, fresh process instance)
        const wOut = [], wErr = [];
        const w0 = performance.now();
        const wCode = await runSods(prog, (fd, b) => { (fd === 1 ? wOut : wErr).push(Buffer.from(b)); return b.length; }, {
            argv, env: opts.env ?? [],
            realtimeMilliseconds: () => 1700000000000,
        });
        const w1 = performance.now();
        warmMs.push(w1 - w0);

        lastOut = Buffer.concat(cOut);
        lastErr = Buffer.concat(cErr);
        lastCode = cCode;
        assert.equal(wCode, cCode);
        assert.ok(Buffer.concat(wOut).equals(lastOut));
        assert.ok(Buffer.concat(wErr).equals(lastErr));
        lastStats = prog.stats ?? null;
    }
    return {
        prep: median(prepMs),
        cold: median(coldMs),
        warm: median(warmMs),
        totalCold: median(prepMs.map((p, i) => p + coldMs[i])),
        out: lastOut, err: lastErr, code: lastCode, stats: lastStats,
    };
}

async function benchProto(elf, argv, opts = {}, trials = 3) {
    const prepMs = [], coldMs = [], warmMs = [], relocMs = [];
    let lastOut, lastErr, lastCode, lastColdStats, lastWarmStats;
    for (let t = 0; t < trials; ++t) {
        const engine = await openProto(rulesWasm, runnerWasm);
        const t0 = performance.now();
        const img = await admitElf(engine, elf);
        const t1 = performance.now();
        prepMs.push(t1 - t0);

        // Cold run
        const cOut = [], cErr = [];
        const c0 = performance.now();
        const cr = await runProto(img, (fd, b) => { (fd === 1 ? cOut : cErr).push(Buffer.from(b)); return b.length; }, {
            argv, env: opts.env ?? [], files: opts.files ?? [],
            realtimeMilliseconds: () => 1700000000000,
        });
        const c1 = performance.now();
        assert.equal(cr.stopCode, 0, `proto cold stopped with ${cr.stopCode} rip=0x${cr.faultRip.toString(16)}`);
        coldMs.push(c1 - c0);

        // Warm run
        const wOut = [], wErr = [];
        const w0 = performance.now();
        const wr = await runProto(img, (fd, b) => { (fd === 1 ? wOut : wErr).push(Buffer.from(b)); return b.length; }, {
            argv, env: opts.env ?? [], files: opts.files ?? [],
            realtimeMilliseconds: () => 1700000000000,
        });
        const w1 = performance.now();
        assert.equal(wr.stopCode, 0);
        warmMs.push(w1 - w0);

        // Relocated run (for PIE binaries)
        if (opts.testReloc) {
            const rOut = [], rErr = [];
            const r0 = performance.now();
            const rr = await runProto(img, (fd, b) => { (fd === 1 ? rOut : rErr).push(Buffer.from(b)); return b.length; }, {
                argv, env: opts.env ?? [], files: opts.files ?? [],
                loadBias: 0x623400000000n,
                realtimeMilliseconds: () => 1700000000000,
            });
            const r1 = performance.now();
            assert.equal(rr.stopCode, 0);
            assert.equal(rr.exitStatus, cr.exitStatus);
            assert.ok(Buffer.concat(rOut).equals(Buffer.concat(cOut)));
            relocMs.push(r1 - r0);
        }

        lastOut = Buffer.concat(cOut);
        lastErr = Buffer.concat(cErr);
        lastCode = cr.exitStatus;
        lastColdStats = cr.stats;
        lastWarmStats = wr.stats;
        assert.equal(wr.exitStatus, cr.exitStatus);
        assert.ok(Buffer.concat(wOut).equals(lastOut));
        assert.ok(Buffer.concat(wErr).equals(lastErr));
    }
    return {
        prep: median(prepMs),
        cold: median(coldMs),
        warm: median(warmMs),
        reloc: relocMs.length ? median(relocMs) : null,
        totalCold: median(prepMs.map((p, i) => p + coldMs[i])),
        out: lastOut, err: lastErr, code: lastCode,
        coldStats: lastColdStats, warmStats: lastWarmStats,
    };
}

function fmt(n) { return n.toFixed(2).padStart(7); }

async function compare(name, elf, argv, opts = {}, trials = 3) {
    const s = await benchSods(elf, argv, opts, trials);
    const p = await benchProto(elf, argv, opts, trials);
    assert.equal(p.code, s.code, `${name}: exit code mismatch`);
    assert.ok(p.out.equals(s.out), `${name}: stdout mismatch`);
    assert.ok(p.err.equals(s.err), `${name}: stderr mismatch`);
    const mips = p.coldStats.retired / (p.warm * 1000);
    console.log(`\n=== ${name} (verified byte-for-byte identical, exit=${p.code}) ===`);
    console.log(`  Baseline Sods: prep=${fmt(s.prep)} ms | cold=${fmt(s.cold)} ms | totalCold=${fmt(s.totalCold)} ms | warm=${fmt(s.warm)} ms`);
    console.log(`  Proto (Wasm) : prep=${fmt(p.prep)} ms | cold=${fmt(p.cold)} ms | totalCold=${fmt(p.totalCold)} ms | warm=${fmt(p.warm)} ms${p.reloc !== null ? ` | reloc=${fmt(p.reloc)} ms` : ""}`);
    console.log(`  Speedup      : cold=${(s.cold / p.cold).toFixed(2)}x | totalCold=${(s.totalCold / p.totalCold).toFixed(2)}x | warm=${(s.warm / p.warm).toFixed(2)}x`);
    console.log(`  Proto Work   : retired=${p.coldStats.retired} (${mips.toFixed(1)} MIPS warm) | dispMiss=${p.coldStats.dispMisses} | vAuth=${p.coldStats.vAuth} | bRead=${p.coldStats.bRead} | dRule=${p.coldStats.dRule} | warm_delta_bRead=${p.warmStats.bRead - p.coldStats.bRead} | warm_delta_dRule=${p.warmStats.dRule - p.coldStats.dRule}`);
}

// 1. Pinned BusyBox startup (cold & warm)
await compare("1. BusyBox startup (printf+stderr+exit37)", busyboxElf, [
    "sh", "-c", "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37",
], { env: ["PATH=/usr/bin", "HOME=/"], testReloc: true }, 5);

// 2. Pinned Bash startup (official timing harness script, cold/warm/reloc)
await compare("2. Bash startup (official timing script)", bashElf, [
    "bash", "--noprofile", "--norc", "-c",
    `printf '%s\\n' "$1"; printf 'err:%s\\n' "$1" >&2; printf 'post:%s\\n' "$1"; exit 37`,
    "sh", "0123456789abcdef01234567",
], { env: [], files: bashFiles, testReloc: true }, 5);

// 3. Cold indirect-branch burst (2,000 unique 1-shot indirect call targets!)
await compare("3. Cold indirect-branch burst (2,000 1-shot targets)", coldIndElf, ["cold_indirect"], {}, 5);

// 4. BusyBox shell loop (no %, so baseline Sods can also run it!)
await compare("4. BusyBox loop (sum i^2 for i=1..50, ~1.5M insns)", busyboxElf, [
    "sh", "-c", `s=0; i=1; while [ "$i" -le 50 ]; do s=$((s + i * i)); i=$((i + 1)); done; printf 'sum=%d\\n' "$s"; exit 0`,
], { env: ["PATH=/usr/bin", "HOME=/"] }, 3);

// 5. Bash shell loop (Fibonacci-30, no %, ~2.6M insns)
await compare("5. Bash loop (Fibonacci-30, ~2.6M insns)", bashElf, [
    "bash", "--noprofile", "--norc", "-c",
    `a=0; b=1; i=0; while (( i < 30 )); do t=$((a + b)); a=$b; b=$t; ((i++)); done; printf 'fib30=%d\\n' "$a"; exit 0`,
], { env: [], files: bashFiles }, 3);

// 6. Pure tight compute loop (10,000,000 iterations = 60,000,000 retired x86 insns!)
{
    const nt0 = performance.now();
    const natOut = execFileSync(hotLoopPath);
    const natMs = performance.now() - nt0;
    console.log(`\nNative x86-64 Linux hot_loop.elf (60M insns): ${natMs.toFixed(2)} ms (checksum=0x${natOut.readBigUInt64LE(0).toString(16)})`);
}
await compare("6. Hot tight compute loop (10M iters = 60M insns)", hotLoopElf, ["hot_loop"], {}, 3);
