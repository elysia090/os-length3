import { BUILD, TMP, fixture } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { openProto, admitElf, runProto } from "./host.mjs";


const rulesWasm = readFileSync(`${BUILD}/rules.wasm`);
const runnerWasm = readFileSync(`${BUILD}/runner.wasm`);
const engine = await openProto(rulesWasm, runnerWasm);

function assembleElf(name, asmSrc) {
    const sPath = `${TMP}/${name}.S`;
    const oPath = `${TMP}/${name}.o`;
    const ePath = `${TMP}/${name}.elf`;
    writeFileSync(sPath, asmSrc);
    execFileSync("as", ["--64", "-o", oPath, sPath]);
    execFileSync("ld", ["-static", "--no-dynamic-linker", "-Ttext=0x401000", "-z", "max-page-size=4096", "-o", ePath, oPath]);
    return readFileSync(ePath);
}

// ============================================================================
// Witness 1–3: Theorem A2 (All-prefix, Mid-loop #PF including insn-0 iter>=2 RFLAGS, Mid-loop Stop)
// ============================================================================
const advElf = assembleElf("t1_adv", `
.text
.global _start
_start:
    /* Loop 1: 2500 iterations * 4 insns = 10,000 > W_COLD(6144) -> promotes to Tier-1!
       Before loop, set CF=1; inside loop, xor clears CF=0; dec MUST preserve CF=0 on exit! */
    mov $0xffffffffffffffff, %rax
    add $1, %rax              /* CF = 1 */
    mov $2500, %rcx
    mov $0x12345, %rax
    mov $0x9e3779b9, %rdx
.L1:
    add %rdx, %rax
    xor %rdx, %rax            /* clears CF = 0 */
    dec %rcx                  /* MUST preserve CF = 0! */
    jnz .L1
    setc %bl                  /* MUST be 0! */
    movzx %bl, %rbx

    mov (%rsp), %rdi          /* argc */
    cmp $2, %rdi
    je .Ldo_fault_mid
    cmp $3, %rdi
    jge .Ldo_fault_idx0

    xor %rbx, %rax
    sub $16, %rsp
    mov %rax, (%rsp)
    mov $1, %edi
    mov %rsp, %rsi
    mov $8, %edx
    mov $1, %eax
    syscall
    xor %edi, %edi
    mov $60, %eax
    syscall

.Ldo_fault_mid:
    /* 2000 * 4 = 8000 > W_COLD(6144): promotes in Tier-1, then faults on iter 2001 at STACK_VA - 8 */
    mov $0x7fffffc03e80, %rsi
    xor %eax, %eax
.L2:
    sub $8, %rsi
    mov (%rsi), %rdx          /* faults at rsi == 0x7fffffbffff8 INSIDE Tier-1 (index 1, after sub) */
    xor %rdx, %rax
    jmp .L2

.Ldo_fault_idx0:
    /* Adversarial Theorem A2 T2+T3 test: LOAD is at index 0 BEFORE any flag writer in the iteration!
       Pre-loop flags have CF=1, ZF=1; loop tail sets SF=1/ZF=0/CF=0 via sub;
       Iteration 2001 faults at index 0 -> rollback MUST preserve iter 2000's tail RFLAGS, NOT pre-loop RFLAGS! */
    mov $0x7fffffc03e78, %rsi
    mov $0xffffffffffffffff, %rax
    add $1, %rax              /* pre-loop CF=1, ZF=1 */
.L3:
    mov (%rsi), %rdx          /* index 0: faults at rsi == 0x7fffffbffff8 on iter 2001 INSIDE Tier-1! */
    xor %rdx, %rax
    sub $8, %rsi              /* tail flag-writer: ZF=0, CF=0 */
    jmp .L3
`);
const advImg = await admitElf(engine, advElf);

// 1. All-prefix equivalence across budgets: [1, 7, 13, 100, 0]
{
    const outputs = [];
    let refRet = null;
    for (const b of [1, 7, 13, 100, 0]) {
        const chunks = [];
        const r = await runProto(advImg, (fd, bytes) => { chunks.push(Buffer.from(bytes)); return bytes.length; }, {
            argv: ["t1_adv"], budget: b,
        });
        assert.equal(r.stopCode, 0);
        assert.equal(r.exitStatus, 0);
        const out = Buffer.concat(chunks);
        if (b === 0) assert.ok(r.stats.jitBound >= 1 && r.stats.jitEntries >= 1, "Tier-1 MUST have promoted & run!");
        if (b === 1) assert.equal(r.stats.jitEntries, 0, "budget=1 never enters Tier-1");
        if (refRet === null) refRet = r.stats.retired;
        assert.equal(r.stats.retired, refRet, `exact retired count must match for budget=${b}`);
        outputs.push([b, out.toString("hex")]);
    }
    for (const [b, hex] of outputs) {
        assert.equal(hex, outputs[0][1], `output for budget=${b} must match budget=1 bit-for-bit!`);
    }
    console.log(`PASS: Theorem A2 (1): All-prefix equivalence across budgets [1, 7, 13, 100, 0] (retired=${refRet}, out=${outputs[0][1]})`);
}

// 2a & 2b. Exact mid-loop #PF rollback (both mid-iteration AND index-0 on iter >= 2 with RFLAGS check!)
for (const [label, argv] of [
    ["mid-iteration #PF", ["t1_adv", "fault"]],
    ["index-0 iter>=2 #PF (tail RFLAGS preservation!)", ["t1_adv", "fault", "idx0"]],
]) {
    let snapStep = null, snapJit = null;
    const capture = (target) => ({
        onSlice: null,
        argv,
        budget: target,
    });
    // Run via direct runner inspection by wrapping onSlice? Wait: runProto returns pc/faultVec/faultCr2/faultRip/retired,
    // and we can verify full architectural state including RFLAGS by stopping 1 step before? Even better: on STOP_FAULT
    // let's verify faultVec, faultCr2, faultRip, pc, retired AND run a 1-step-before snapshot!
    const rStep = await runProto(advImg, (fd, b) => b.length, capture(1));
    const rJit = await runProto(advImg, (fd, b) => b.length, capture(0));
    assert.equal(rStep.stopCode, 2, "STOP_FAULT");
    assert.equal(rJit.stopCode, 2, "STOP_FAULT in Tier-1");
    assert.ok(rJit.stats.jitEntries >= 2, `${label}: Loop MUST have executed inside Tier-1 before faulting!`);
    assert.equal(rJit.faultVec, rStep.faultVec, "exact faultVec");
    assert.equal(rJit.faultCr2, rStep.faultCr2, "exact faultCr2");
    assert.equal(rJit.faultRip, rStep.faultRip, "exact faultRip");
    assert.equal(rJit.pc, rStep.pc, "exact PC");
    assert.equal(rJit.stats.retired, rStep.stats.retired, "exact retired count at Tier-1 fault!");
    assert.equal(rJit.faultCr2, 0x7fffffbffff8n);
    console.log(`PASS: Theorem A2 (2): ${label} exact (CR2=0x${rJit.faultCr2.toString(16)}, RIP=0x${rJit.faultRip.toString(16)}, retired=${rJit.stats.retired} == budget=1)`);
}

// Also verify exact RFLAGS after index-0 iter>=2 #PF directly via Wasm instance check!
{
    async function runFaultSnap(budget) {
        let Mref = null;
        const R = advImg.R;
        const runnerInst = await WebAssembly.instantiate(engine.runnerMod, {
            rules: R,
            io: { write: () => 0, realtime: () => 0n },
        });
        const M = runnerInst.exports;
        M.initProcess(0n, 0);
        const srcMem = new Uint8Array(R.memory.buffer), dstMem = new Uint8Array(M.memory.buffer);
        for (let i = 0; i < R.elfSegCount(); ++i) {
            const fsz = R.elfSegFilesz(i);
            if (fsz > 0) dstMem.set(srcMem.subarray(R.elfSrcBase() + R.elfSegSrcOff(i), R.elfSrcBase() + R.elfSegSrcOff(i) + fsz), M.segPhys(i));
        }
        const argv = ["t1_adv", "f", "0"];
        const enc = argv.map((s) => new TextEncoder().encode(s));
        const tot = enc.reduce((a, b) => a + b.length + 1, 0);
        const lv = new Uint32Array(M.memory.buffer, M.lengthsPtr(), enc.length);
        enc.forEach((b, i) => { lv[i] = b.length; });
        const sp = M.stringsPtr(tot);
        const u8 = new Uint8Array(M.memory.buffer);
        let cur = sp;
        for (const b of enc) { u8.set(b, cur); u8[cur + b.length] = 0; cur += b.length + 1; }
        M.setupEntry(argv.length, 0, tot, 0n, 0n);
        const jitImports = { e: { m: M.memory, r: M.jitRead, w: M.jitWrite } };
        let sc;
        for (;;) {
            sc = M.execRun(budget);
            if (sc === 6) {
                const wb = new Uint8Array(M.memory.buffer, M.jitWasmPtr(), M.jitWasmLen()).slice();
                const mod = await WebAssembly.compile(wb);
                const inst = new WebAssembly.Instance(mod, jitImports);
                M.jitBind(M.jitHeaderDisp(), M.__indirect_function_table.grow(1, inst.exports.f));
                continue;
            }
            if (sc !== 1) break;
        }
        return {
            sc,
            pc: M.getPc(),
            rflags: M.getRflags(),
            gprs: Array.from({ length: 16 }, (_, i) => M.getGpr(i)),
            retired: M.statsRetired(),
            jitEntries: Number(M.statsJitEntries()),
        };
    }
    const f1 = await runFaultSnap(1);
    const f0 = await runFaultSnap(0);
    assert.equal(f0.sc, 2);
    assert.ok(f0.jitEntries >= 2, "must fault inside Tier-1");
    assert.equal(f0.pc, f1.pc, "exact PC at index-0 iter>=2 #PF");
    assert.equal(f0.rflags, f1.rflags, "exact RFLAGS at index-0 iter>=2 #PF (NOT stale pre-loop flags!)");
    assert.deepEqual(f0.gprs, f1.gprs, "exact 16 GPRs at index-0 iter>=2 #PF");
    assert.equal(f0.retired, f1.retired);
    console.log(`PASS: Theorem A2 (2b): Index-0 iter>=2 #PF full architectural state (PC, 16 GPRs, RFLAGS=0x${f0.rflags.toString(16)}) matches budget=1 BIT-FOR-BIT!`);
}

// 3. External Stop mid-loop at exact instruction #8000 (INSIDE Tier-1!): compare budget=200 vs budget=1!
{
    async function stopAt(budget, targetSlices) {
        let slices = 0;
        let snap = null;
        const r = await runProto(advImg, (fd, b) => b.length, {
            argv: ["t1_adv"], budget,
            onSlice(M) {
                if (++slices === targetSlices) {
                    M.requestStop();
                    snap = {
                        pc: M.getPc(),
                        rflags: M.getRflags(),
                        gprs: Array.from({ length: 16 }, (_, i) => M.getGpr(i)),
                        retired: M.statsRetired(),
                        jitEntries: Number(M.statsJitEntries()),
                    };
                }
            },
        });
        assert.equal(r.stopCode, 4, "STOP_EXTERNAL");
        return snap;
    }
    const s1 = await stopAt(1, 8000);
    const s200 = await stopAt(200, 40);
    assert.equal(s200.retired, 8000n);
    assert.ok(s200.jitEntries >= 1, "Stop MUST occur while executing inside Tier-1!");
    assert.equal(s200.pc, s1.pc, "exact PC at mid-loop Stop");
    assert.equal(s200.rflags, s1.rflags, "exact RFLAGS at mid-loop Stop");
    assert.deepEqual(s200.gprs, s1.gprs, "exact 16 GPRs at mid-loop Stop");
    console.log(`PASS: Theorem A2 (3): Tier-1 mid-loop Stop at insn #8000 matches budget=1 on PC, 16 GPRs, RFLAGS (0x${s200.rflags.toString(16)})!`);
}

// ============================================================================
// Witness 4: Theorem C1 — Per-Entry Profitability Gate (K_ENTER) & Cold vs Warm Ski-Rental (W_COLD vs W_WARM)
// ============================================================================
{
    // 4a. Short-trip-per-entry anti-thrashing: 3-insn inner loop running 3 iters/call (2 back-edges -> work/entry = 6 <= K_ENTER=32)
    //     called 5,000 times (total in-loop work = 30,000 >> W_COLD = 6,144)!
    //     Must NOT promote the short-trip inner loop (jitBound == 0)!
    const shortTripElf = assembleElf("t1_short_trip", `
.text
.global _start
_start:
    mov $5000, %r8
    xor %eax, %eax
.Louter:
    mov $3, %rcx              /* 3 iterations = 2 back-edges -> work/entry = 6 <= K_ENTER(32)! */
.Linner:
    add $1, %rax
    dec %rcx
    jnz .Linner
    /* Put a CALL/RET boundary between outer iterations so outer loop itself isn't a Tier-1 leaf trace */
    call .Lnoop
    dec %r8
    jnz .Louter
    mov %eax, %edi
    and $0xff, %edi
    mov $60, %eax
    syscall
.Lnoop:
    ret
`);
    const stImg = await admitElf(engine, shortTripElf);
    const rSt = await runProto(stImg, () => 0, { argv: ["st"] });
    assert.equal(rSt.stopCode, 0);
    assert.equal(rSt.exitStatus, (5000 * 3) & 0xff);
    assert.equal(rSt.stats.jitBound, 0, "Theorem C1 Gate 1: short-trip loop (avg work/entry=6 <= K_ENTER=32) MUST NOT promote!");
    assert.equal(rSt.stats.jitEntries, 0);
    console.log(`PASS: Theorem C1 (4a): Short-trip loop (5,000 calls x 3 iters = 30k work, avg 6/entry <= K_ENTER=32) -> jitBound=0 (zero thrashing!)`);

    // 4b. Ski-Rental Cold vs Warm break-even work: 6-insn loop parameterized by argv[1] length? Even cleaner:
    //     pass trip count via argc (or parse decimal argv[1])! Let's parse simple decimal argv[1] in asm!
    const sweepElf = assembleElf("t1_sweep", `
.text
.global _start
_start:
    /* Parse decimal integer from argv[1] into %rcx (using call so parser loop doesn't promote) */
    mov 16(%rsp), %rsi
    xor %rcx, %rcx
.Lparse:
    movzbl (%rsi), %edx
    test %dl, %dl
    jz .Lparsed
    sub $48, %dl
    imul $10, %rcx, %rcx
    add %rdx, %rcx
    inc %rsi
    call .Lret
    jmp .Lparse
.Lret:
    ret
.Lparsed:
    /* Exact 6-instruction loop: work per back-edge = 6!
       Cold W_COLD = 6144 -> promotes at >= 1024 back-edges (N >= 1025).
       Warm W_WARM = 768  -> promotes at >= 128 back-edges  (N >= 129)! */
    xor %eax, %eax
    mov $1, %rbx
    mov $3, %rdx
.Lhot:
    add %rbx, %rax
    xor %rdx, %rax
    add %rdx, %rbx
    xor %rax, %rdx
    dec %rcx
    jnz .Lhot
    mov %eax, %edi
    and $0xff, %edi
    mov $60, %eax
    syscall
`);
    // Cold runs (fresh admitElf each time):
    for (const [n, expectJit] of [[100, 0], [1000, 0], [1050, 1]]) {
        const img = await admitElf(engine, sweepElf);
        const r = await runProto(img, () => 0, { argv: ["sweep", String(n)] });
        assert.equal(r.stopCode, 0);
        assert.equal(r.stats.jitBound, expectJit, `Cold N=${n} (work=${(n - 1) * 6}) expected jitBound=${expectJit}, got ${r.stats.jitBound}`);
    }
    // Warm/Relocated check: first run N=1050 (compiles & marks RDISP_HAS_PIC_LOOP in Layer 1),
    // then run N=140 (work = 139*6 = 834 >= W_WARM=768, far below W_COLD=6144!) on SAME image!
    const sharedSweepImg = await admitElf(engine, sweepElf);
    const rCold = await runProto(sharedSweepImg, () => 0, { argv: ["sweep", "1050"] });
    assert.equal(rCold.stats.jitBound, 1);
    assert.equal(rCold.stats.jitModCompiles, 1);
    const rWarm = await runProto(sharedSweepImg, () => 0, { argv: ["sweep", "140"] });
    assert.equal(rWarm.stopCode, 0);
    assert.equal(rWarm.stats.jitBound, 1, "Theorem C1 Warm threshold W_WARM=768 MUST promote at N=140 (work=834)!");
    assert.equal(rWarm.stats.jitModCompiles, 1, "ZERO new Wasm compiles on Warm promotion!");
    assert.equal(rWarm.stats.jitModHits, 1, "100% PIC Wasm module cache hit!");
    const rBelowWarm = await runProto(sharedSweepImg, () => 0, { argv: ["sweep", "100"] });
    assert.equal(rBelowWarm.stats.jitBound, 0, "Below W_WARM=768 (N=100, work=594) MUST NOT even instantiate!");
    console.log(`PASS: Theorem C1 (4b): Ski-Rental Cold(W_COLD=6144: N=1000->0, N=1050->1) vs Warm(W_WARM=768: N=100->0, N=140->1 with 0 compiles & 1 PIC hit)!`);
}

// ============================================================================
// Witness 5: Theorem C2 — Real Bash Bias-Independent Relative Dispatch + PIC Tier-1 Sharing
// ============================================================================
{
    const bashElf = readFileSync(fixture("SODS_BASH_ELF"));
    const bashFiles = JSON.parse(readFileSync(fixture("SODS_GRANTS_JSON"), "utf8")).map(
        (e) => (e.bytes !== undefined ? { ...e, bytes: Uint8Array.from(e.bytes) } : e)
    );
    const dec = new TextDecoder();
    const img = await admitElf(engine, bashElf);
    const argv = ["bash", "--noprofile", "--norc", "-c", "printf 'ok\\n'; exit 37"];

    const outA = [];
    const rA = await runProto(img, (fd, b) => { outA.push(dec.decode(b)); return b.length; }, {
        argv, files: bashFiles, loadBias: 0x555500000000n,
    });
    assert.equal(rA.stopCode, 0);
    assert.equal(rA.exitStatus, 37);
    assert.equal(outA.join(""), "ok\n");
    const compAfterA = rA.stats.jitModCompiles;
    assert.ok(compAfterA >= 2, `expected Bash to compile genuinely hot loops (>= W_COLD), got ${compAfterA}`);

    // Process B: COMPLETELY DIFFERENT loadBias (0x678900000000)
    const outB = [];
    const rB = await runProto(img, (fd, b) => { outB.push(dec.decode(b)); return b.length; }, {
        argv, files: bashFiles, loadBias: 0x678900000000n,
    });
    assert.equal(rB.stopCode, 0);
    assert.equal(rB.exitStatus, 37);
    assert.equal(outB.join(""), "ok\n");
    assert.equal(rB.stats.dispMisses, 0, "Theorem C2: ZERO S_disp misses on relocated loadBias!");
    assert.equal(rB.stats.bPlace, 0, "Theorem C2: ZERO placement bindings on relocated loadBias!");
    assert.equal(rB.stats.bRead, rA.stats.bRead, "Delta B_read == 0!");
    assert.equal(rB.stats.dRule, rA.stats.dRule, "Delta D_rule == 0!");
    assert.equal(rB.stats.vAuth, rA.stats.vAuth, "Theorem C2 + Invariant I2: EVERY executable page still positively verified in Process B!");
    assert.equal(rB.stats.jitModCompiles, compAfterA, "ZERO new Tier-1 Wasm compiles on relocated loadBias!");
    assert.equal(rB.stats.jitModHits, compAfterA, "100% PIC Tier-1 cache hit across loadBias!");

    // Process C: DIFFERENT Bash script at a 3rd loadBias (0x712300000000) sharing Layer 1 rel_disp!
    const outC = [];
    const rC = await runProto(img, (fd, b) => { outC.push(dec.decode(b)); return b.length; }, {
        argv: ["bash", "--noprofile", "--norc", "-c", "for i in 1 2 3; do echo $i; done"],
        files: bashFiles,
        loadBias: 0x712300000000n,
    });
    assert.equal(rC.stopCode, 0);
    assert.equal(rC.exitStatus, 0);
    assert.equal(outC.join(""), "1\n2\n3\n");
    assert.ok(rC.stats.dispMisses > 0 && rC.stats.dispMisses < rA.stats.dispMisses / 2,
        `Process C should only resolve novel PCs (${rC.stats.dispMisses} << ${rA.stats.dispMisses})`);

    console.log(`PASS: Theorem C2 (5): Real Bash Relocated (0x5555.. -> 0x6789..): dispMisses=${rA.stats.dispMisses}->${rB.stats.dispMisses}, bPlace=${rA.stats.bPlace}->${rB.stats.bPlace}, vAuth=${rB.stats.vAuth}, PIC loops=${compAfterA} (0 compiles), diff-script C dispMisses=${rC.stats.dispMisses}!`);
}

console.log("\nALL THEOREM A2, C1, AND C2 ADVERSARIAL WITNESSES PASSED!");
