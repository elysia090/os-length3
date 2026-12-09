import { BUILD, fixture } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { openProto, admitElf, runProto } from "./host.mjs";


const rulesBytes = readFileSync(`${BUILD}/rules.wasm`);
const runnerBytes = readFileSync(`${BUILD}/runner.wasm`);
const pagedBytes = readFileSync(`${BUILD}/paged_vm.wasm`);

const [rulesMod, pagedMod] = await Promise.all([
    WebAssembly.compile(rulesBytes),
    WebAssembly.compile(pagedBytes),
]);

async function makePagedVm(sharedRules = null) {
    const rulesInst = sharedRules ?? await WebAssembly.instantiate(rulesMod);
    const vmInst = await WebAssembly.instantiate(pagedMod, { rules: rulesInst.exports });
    const V = vmInst.exports;
    const R = rulesInst.exports;
    V.vmReset();
    return { V, R, rulesInst };
}

function loadBytes(V, pf, off, bytes) {
    for (let i = 0; i < bytes.length; ++i) V.loadPhysByte(pf, off + i, bytes[i]);
}
function readOut(V) {
    const len = V.outLen();
    return Array.from(new Uint8Array(V.memory.buffer, V.outPtr(), len));
}

let passed = 0;
async function test(name, fn) {
    await fn();
    ++passed;
    console.log(`PASS: ${name}`);
}

// ============================================================================
// Witness 1: F_XOR(K) & F_pages(P) — Lower-bound tightness with 0 Wasm compiles
// ============================================================================
await test("Witness 1a: F_XOR(K=256) exact Emit sensitivity & B_read with 0 module compiles", async () => {
    const K = 256;
    const bits = new Uint8Array(K);
    for (let i = 0; i < K; ++i) bits[i] = (i * 37 + 13) & 1;

    async function runXor(bitArr) {
        const { V, R } = await makePagedVm();
        V.mapPage(1, 10, 0, 1); // VP 1 -> PF 10 (RX)
        V.resetCounters();
        // xor eax, eax (31 c0); K * (xor al, imm8 -> 34 b); mov edi, eax (89 c7); mov eax, 60 (b8 3c 00 00 00); syscall (0f 05)
        const code = [0x31, 0xc0];
        for (let i = 0; i < K; ++i) code.push(0x34, bitArr[i]);
        code.push(0x89, 0xc7, 0xb8, 0x3c, 0x00, 0x00, 0x00, 0x0f, 0x05);
        loadBytes(V, 10, 0, code);
        V.setPc(0x1000n);
        const sc = V.execRun(0);
        assert.equal(sc, 0, "STOP_EXIT");
        return {
            exit: V.exitStatus(),
            bRead: Number(V.statBRead()),
            vAuth: Number(V.statVAuth()),
            bPlace: Number(V.statBPlace()),
            dRule: Number(R.statsDRule()),
            codeLen: code.length,
        };
    }

    const expected = bits.reduce((a, b) => a ^ b, 0);
    const r0 = await runXor(bits);
    assert.equal(r0.exit, expected);
    assert.equal(r0.bRead, r0.codeLen, "reads exactly executed bytes");
    assert.equal(r0.vAuth, 1, "1 page authorization for 1 code page");
    assert.equal(r0.bPlace, K + 4);
    // PIC deduplication: all 256 `xor al, 0` and `xor al, 1` collapse to just 2 rules (+ 4 epilogue/prologue = 6)!
    assert.equal(r0.dRule, 6, "256 xor-al instructions collapse to 2 PIC rules!");

    // Flipping ANY single reached bit flips Emit (exit status):
    for (const idx of [0, 1, 127, 255]) {
        const flipped = bits.slice();
        flipped[idx] ^= 1;
        const r1 = await runXor(flipped);
        assert.equal(r1.exit, expected ^ 1, `bit ${idx} flip must change Emit`);
    }
});

await test("Witness 1b: F_pages(P=8) exact page authority count V_auth == P", async () => {
    const P = 8;
    const { V } = await makePagedVm();
    for (let i = 0; i < P; ++i) {
        const vp = 1 + i;
        const pf = 200 - i * 7; // physically scattered frames
        V.mapPage(vp, pf, 0, 1);
        if (i + 1 < P) {
            // nop (90); jmp +4090 -> next page start (e9 fa 0f 00 00: 1 + 5 = 6, + 0xffa = 0x1000)
            loadBytes(V, pf, 0, [0x90, 0xe9, 0xfa, 0x0f, 0x00, 0x00]);
        } else {
            // mov edi, 99; mov eax, 60; syscall
            loadBytes(V, pf, 0, [0xbf, 99, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
        }
    }
    V.resetCounters();
    V.setPc(0x1000n);
    assert.equal(V.execRun(0), 0);
    assert.equal(V.exitStatus(), 99);
    assert.equal(Number(V.statVAuth()), P, "V_auth must equal exact number of distinct pages P");
});

// ============================================================================
// Witness 2: F_xpage on PHYSICALLY DISTANT frames (PF 7 and PF 200)
//   2a: Direct I_phys invalidation on distant PF 200 (zero -14 B scan!)
//   2b: Row 4b remap VP 2 -> PF 201 with ZERO RAM writes!
//   2c: Revoke VP 2 to NX -> #PF(CR2 = 0x2000, RIP = 0x1ffe), B_place = 0, U_fault = 1
// ============================================================================
await test("Witness 2a/2b/2c: Cross-page instruction on physically distant frames (PF 7 & PF 200/201)", async () => {
    const { V } = await makePagedVm();
    // VP 1 -> PF 7 (RWX), VP 2 -> PF 200 (RWX), VP 5 -> PF 50 (RW data buffer)
    V.mapPage(1, 7, 1, 1);
    V.mapPage(2, 200, 1, 1);
    V.mapPage(5, 50, 1, 0);

    // At 0x1ffe (last 2 bytes of VP 1 / PF 7): 5-byte `mov eax, 0x11223344` = b8 44 33 22 11
    //   PF 7[0xffe..0xfff] = b8 44
    //   PF 200[0x000..0x002] = 33 22 11
    // At 0x2003 (PF 200[3..]):
    //   mov dword [0x5000], eax  (c7? no, 89 04 25 00 50 00 00)
    //   mov edi, 1; mov esi, 0x5000; mov edx, 4; mov eax, 1; syscall  (write 4 bytes!)
    //   mov edi, 0; mov eax, 60; syscall
    const tailCode = [
        0x89, 0x04, 0x25, 0x00, 0x50, 0x00, 0x00, // mov [0x5000], eax
        0xbf, 0x01, 0x00, 0x00, 0x00,             // mov edi, 1
        0xbe, 0x00, 0x50, 0x00, 0x00,             // mov esi, 0x5000
        0xba, 0x04, 0x00, 0x00, 0x00,             // mov edx, 4
        0xb8, 0x01, 0x00, 0x00, 0x00,             // mov eax, 1 (write)
        0x0f, 0x05,                               // syscall
        0xbf, 0x00, 0x00, 0x00, 0x00,             // mov edi, 0
        0xb8, 0x3c, 0x00, 0x00, 0x00,             // mov eax, 60 (exit)
        0x0f, 0x05,                               // syscall
    ];
    loadBytes(V, 7, 0xffe, [0xb8, 0x44]);
    loadBytes(V, 200, 0x000, [0x33, 0x22, 0x11, ...tailCode]);
    // Pre-populate physically distinct frame PF 201 for Row 4b remap test (ZERO RAM writes later!)
    loadBytes(V, 201, 0x000, [0xaa, 0xbb, 0xcc, ...tailCode]);

    // Run 1: initial execution across PF 7 and PF 200
    V.resetCounters();
    V.setPc(0x1ffen);
    assert.equal(V.execRun(0), 0);
    assert.deepEqual(readOut(V), [0x44, 0x33, 0x22, 0x11]);
    assert.equal(Number(V.statPage1Probes()), 1);
    assert.equal(Number(V.statVAuth()), 2, "verified VP 1 and VP 2");

    // 2a: Write to physically distant PF 200[0] (790 KiB away from PF 7!)
    V.resetCounters();
    V.writePhysByte(200, 0, 0x99);
    assert.equal(Number(V.statTRange()), 1);
    assert.equal(Number(V.statCCand()), 1, "I_phys directly found the 1 cross-page span on PF 200!");
    assert.equal(Number(V.statUDep()), 1, "exactly 1 cross-page span invalidated!");

    // Re-run from 0x1ffe -> must reflect mutated 0x99!
    V.setPc(0x1ffen);
    assert.equal(V.execRun(0), 0);
    assert.deepEqual(readOut(V).slice(-4), [0x44, 0x99, 0x22, 0x11]);
    assert.equal(Number(V.statBRead()), 5, "re-read only the 5-byte cross-page instruction");

    // 2b (Row 4b): Remap VP 2 -> PF 201 with ZERO RAM writes!
    V.resetCounters();
    V.mapPage(2, 201, 1, 1);
    assert.equal(Number(V.statTRange()), 0, "ZERO RAM writes during remap!");
    assert.ok(Number(V.statUDep()) >= 1, "I_map invalidated spans depending on VP 2");
    V.resetCounters();
    V.setPc(0x1ffen);
    assert.equal(V.execRun(0), 0);
    assert.deepEqual(readOut(V).slice(-4), [0x44, 0xaa, 0xbb, 0xcc], "new PF 201 bytes observed with 0 RAM writes!");
    assert.ok(Number(V.statBRead()) >= 5, "Row 4b: remap to different PF MUST pay B_read!");
    assert.equal(Number(V.statVAuth()), 1, "ONLY the remapped page VP 2 re-authorized; VP 1 stayed cached in S_page!");

    // 2c: Revoke VP 2 to NX -> genuine #PF(CR2 = 0x2000, RIP = 0x1ffe)
    V.mapPage(2, 201, 1, 0); // exec_ok = 0!
    V.resetCounters();
    V.setPc(0x1ffen);
    const sc = V.execRun(0);
    assert.equal(sc, 2, "STOP_FAULT");
    assert.equal(V.faultVec(), 14, "#PF");
    assert.equal(V.faultCr2(), 0x2000n, "CR2 must point to failing Page 1 base 0x2000");
    assert.equal(V.faultRip(), 0x1ffen, "RIP must remain at instruction start 0x1ffe");
    assert.equal(Number(V.statBPlace()), 0, "failed cross-page fetch MUST NOT publish rule!");
    assert.equal(Number(V.statUFault()), 1, "U_fault accounts for failing Page 1 check");
    assert.equal(Number(V.statBRead()), 2, "B_read accounts for the 2 Page 0 bytes read before Page 1 fault");
});

// ============================================================================
// Witness 3: Old 5 B cross-page -> New 1 B NOP + Page 1 NX! (Review Point #2)
// ============================================================================
await test("Witness 3: Old 5 B cross-page shortened to 1 B NOP + RET with Page 1 NX (ZERO Page 1 probe!)", async () => {
    const { V } = await makePagedVm();
    V.mapPage(1, 7, 1, 1);
    V.mapPage(2, 200, 1, 1);
    V.mapPage(6, 60, 1, 0); // Stack page at 0x6000

    // Install return stub at 0x1000: mov edi, 42; mov eax, 60; syscall
    loadBytes(V, 7, 0x000, [0xbf, 42, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
    // Initially place 5-byte `mov eax, 0x11223344` across 0x1ffe..0x2002 + `ret` at 0x2003
    loadBytes(V, 7, 0xffe, [0xb8, 0x44]);
    loadBytes(V, 200, 0x000, [0x33, 0x22, 0x11, 0xc3]);

    // Push return address 0x1000 on stack at 0x6800
    const sp = 0x6800n;
    for (let i = 0; i < 8; ++i) V.loadPhysByte(60, 0x800 + i, Number((0x1000n >> BigInt(8 * i)) & 0xffn));
    V.setGpr(4, sp);
    V.setPc(0x1ffen);
    assert.equal(V.execRun(0), 0);
    assert.equal(V.exitStatus(), 42);
    assert.equal(V.getGpr(0), 60n);

    // Now: revoke Page 1 to NX, AND replace 0x1ffe with 1-byte NOP (0x90) + 1-byte RET (0xc3)!
    V.mapPage(2, 200, 1, 0); // Page 1 is NOW NX!
    V.writePhysByte(7, 0xffe, 0x90); // NOP
    V.writePhysByte(7, 0xfff, 0xc3); // RET (stays completely inside Page 0!)

    V.resetCounters();
    V.setGpr(4, sp);
    V.setPc(0x1ffen);
    const sc = V.execRun(0);
    assert.equal(sc, 0, "MUST succeed without faulting on Page 1 NX!");
    assert.equal(V.exitStatus(), 42);
    assert.equal(Number(V.statPage1Probes()), 0, "Page 1 MUST NOT be inspected at all!");
    assert.equal(Number(V.statUFault()), 0, "ZERO page faults!");
    assert.equal(Number(V.statBRead()), 2, "ONLY 1 B NOP + 1 B RET read; 0x1000 return stub stayed cached in S_disp!");
});

// ============================================================================
// Witness 4: Invariant I2 — Negative non-caching (NX -> X without INVLPG!)
// ============================================================================
await test("Witness 4: Negative non-caching (P=0/NX -> X without INVLPG succeeds immediately)", async () => {
    const { V } = await makePagedVm();
    V.mapPage(3, 30, 1, 0); // NX!
    loadBytes(V, 30, 0, [0xbf, 77, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);

    V.resetCounters();
    V.setPc(0x3000n);
    assert.equal(V.execRun(0), 2, "must fault while NX");
    assert.equal(V.faultVec(), 14);
    assert.equal(V.faultCr2(), 0x3000n);
    assert.equal(Number(V.statUFault()), 1);

    // Grant X WITHOUT calling INVLPG / on_vpage_change!
    V.grantExecNoFlush(3, 30);
    V.setPc(0x3000n);
    assert.equal(V.execRun(0), 0, "must immediately succeed because NX was NOT cached in S_page!");
    assert.equal(V.exitStatus(), 77);
});

// ============================================================================
// Witness 5: Unrelated write on SAME 4 KiB code page -> C_cand == 0, U_dep == 0
// ============================================================================
await test("Witness 5: Unrelated write on same 4 KiB code page pays C_cand=0, U_dep=0", async () => {
    const { V } = await makePagedVm();
    V.mapPage(1, 7, 1, 1); // RWX code+data on SAME 4 KiB page PF 7!
    // Code at 0x1000..0x1013:
    //   mov dword [0x1800], 0x12345678  (c7 04 25 00 18 00 00 78 56 34 12) [11 B]
    //   dec ecx                         (ff c9) [2 B]
    //   jnz -15 (back to 0x1000)        (75 f1) [2 B]
    //   mov edi, 55; mov eax, 60; syscall
    loadBytes(V, 7, 0x000, [
        0xc7, 0x04, 0x25, 0x00, 0x18, 0x00, 0x00, 0x78, 0x56, 0x34, 0x12,
        0xff, 0xc9,
        0x75, 0xf1,
        0xbf, 55, 0, 0, 0,
        0xb8, 60, 0, 0, 0,
        0x0f, 0x05,
    ]);
    V.resetCounters();
    V.setGpr(1, 100n); // ECX = 100 iterations writing [0x1800] on the SAME code page!
    V.setPc(0x1000n);
    assert.equal(V.execRun(0), 0);
    assert.equal(V.exitStatus(), 55);
    assert.equal(Number(V.statTRange()), 400, "100 x 4-byte writes checked byte_mask");
    assert.equal(Number(V.statCCand()), 0, "ZERO candidates inspected for unrelated same-page writes!");
    assert.equal(Number(V.statUDep()), 0, "ZERO invalidations for unrelated same-page writes!");
    assert.equal(Number(V.statBPlace()), 6, "each of the 6 instructions bound ONCE across 100 iterations!");
});

// ============================================================================
// Witness 6: Invariant I3 — Verification-vs-Revocation & Verification-vs-Stop Race
// ============================================================================
await test("Witness 6a/6b: Verification-vs-Revocation and Verification-vs-Stop race discards stale candidate", async () => {
    // 6a: Revoke between beginVerify and commitAndStep
    {
        const { V } = await makePagedVm();
        V.mapPage(4, 40, 1, 1);
        loadBytes(V, 40, 0, [0xb8, 0x77, 0x00, 0x00, 0x00]); // mov eax, 0x77
        V.resetCounters();
        V.setPc(0x4000n);
        assert.equal(V.beginVerify(0x4000n), 1, "Phase 1 verify succeeded before revoke");
        // Intervening revocation BEFORE publication!
        V.mapPage(4, 40, 1, 0);
        const sc = V.commitAndStep();
        assert.equal(sc, 2, "must fault #PF after discarding stale candidate");
        assert.equal(V.faultVec(), 14);
        assert.equal(V.faultCr2(), 0x4000n);
        assert.equal(Number(V.statStaleDiscards()), 1, "stale candidate explicitly discarded!");
        assert.equal(Number(V.statBPlace()), 0, "stale candidate MUST NOT be published!");
        assert.equal(Number(V.statRetired()), 0, "stale candidate MUST NOT execute!");
        assert.equal(V.getGpr(0), 0n, "RAX untouched!");
    }
    // 6b: Stop between beginVerify and commitAndStep
    {
        const { V } = await makePagedVm();
        V.mapPage(4, 40, 1, 1);
        loadBytes(V, 40, 0, [0xb8, 0x77, 0x00, 0x00, 0x00]);
        V.resetCounters();
        V.setPc(0x4000n);
        assert.equal(V.beginVerify(0x4000n), 1);
        // Intervening Stop BEFORE publication!
        V.requestStop();
        const sc = V.commitAndStep();
        assert.equal(sc, 4, "STOP_EXTERNAL");
        assert.equal(Number(V.statStaleDiscards()), 1);
        assert.equal(Number(V.statBPlace()), 0);
        assert.equal(Number(V.statRetired()), 0);
        assert.equal(V.getGpr(0), 0n);
    }
});

// ============================================================================
// Witness 7: Invariant I5 — Exclusive I/O Ticket Settlement (completed XOR cancelled)
// ============================================================================
await test("Witness 7a/7b: Exclusive I/O ticket settlement (completed XOR cancelled)", async () => {
    const prog = [
        0xbf, 1, 0, 0, 0,             // mov edi, 1
        0xbe, 0x00, 0x50, 0x00, 0x00, // mov esi, 0x5000
        0xba, 4, 0, 0, 0,             // mov edx, 4
        0xb8, 1, 0, 0, 0,             // mov eax, 1 (write)
        0x0f, 0x05,                   // syscall
        0x89, 0xc7,                   // mov edi, eax  (exit with write return value!)
        0xb8, 60, 0, 0, 0,            // mov eax, 60
        0x0f, 0x05,                   // syscall
    ];

    // 7a: Complete wins; late cancel & duplicate complete rejected
    {
        const { V } = await makePagedVm();
        V.mapPage(1, 10, 0, 1);
        V.mapPage(5, 50, 1, 0);
        loadBytes(V, 10, 0, prog);
        V.setAsyncIo(1);
        V.setPc(0x1000n);
        assert.equal(V.execRun(0), 5, "STOP_IO_PENDING");
        assert.equal(V.ioState(), 1, "IO_PENDING");
        const tid = V.ioTicketId();
        const retBefore = V.statRetired();
        // Attempting to run while pending retires ZERO instructions!
        assert.equal(V.execRun(10), 5, "remains STOP_IO_PENDING");
        assert.equal(V.statRetired(), retBefore, "0 instructions retired while ticket pending");
        // Settle completed(4)
        assert.equal(V.settleIoComplete(tid, 4n), 1);
        assert.equal(V.ioState(), 2, "IO_COMPLETED");
        // Late cancel and duplicate complete MUST fail!
        assert.equal(V.settleIoCancel(tid), 0, "cancel after complete MUST be rejected");
        assert.equal(V.settleIoComplete(tid, 99n), 0, "duplicate complete MUST be rejected");
        // Resume and finish with exit code 4
        assert.equal(V.execRun(0), 0, "STOP_EXIT");
        assert.equal(V.exitStatus(), 4);
    }

    // 7b: Cancel/Stop wins; late complete rejected
    {
        const { V } = await makePagedVm();
        V.mapPage(1, 10, 0, 1);
        V.mapPage(5, 50, 1, 0);
        loadBytes(V, 10, 0, prog);
        V.setAsyncIo(1);
        V.setPc(0x1000n);
        assert.equal(V.execRun(0), 5, "STOP_IO_PENDING");
        const tid = V.ioTicketId();
        assert.equal(V.settleIoCancel(tid), 1);
        assert.equal(V.ioState(), 3, "IO_CANCELLED");
        // Late completion MUST be rejected!
        assert.equal(V.settleIoComplete(tid, 4n), 0, "late complete after cancel MUST be rejected!");
        assert.equal(V.getGpr(0), 1n, "RAX NOT overwritten by rejected late completion!");
        assert.equal(V.execRun(10), 4, "remains STOP_EXTERNAL");
    }
});

// ============================================================================
// Witness 8: Bias-Independent Layer 1 Sharing + Owner Isolation on Real Bash
// ============================================================================
await test("Witness 8: Real Bash at two loadBiases with distinct outputs & Delta B_read=0, Delta D_rule=0", async () => {
    const bashBytes = readFileSync(fixture("SODS_BASH_ELF"));
    const bashFiles = JSON.parse(readFileSync(fixture("SODS_GRANTS_JSON"), "utf8"));
    const eng = await openProto(rulesBytes, runnerBytes);
    const img = await admitElf(eng, bashBytes);
    const dec = new TextDecoder();

    const outA = [];
    const rA = await runProto(img, (fd, b) => { outA.push([fd, dec.decode(b)]); return b.length; }, {
        argv: ["/usr/bin/bash", "--noprofile", "--norc", "-c", "printf 'alpha\\n'; exit 11"],
        env: ["PATH=/usr/bin", "HOME=/"],
        files: bashFiles,
        loadBias: 0x555500000000n,
    });
    assert.equal(rA.stopCode, 0);
    assert.equal(rA.exitStatus, 11);
    assert.deepEqual(outA, [[1, "alpha\n"]]);

    const bReadAfterA = rA.stats.bRead;
    const dRuleAfterA = rA.stats.dRule;

    // Run Process B at a COMPLETELY DIFFERENT loadBias with a different script & exit code!
    const outB = [];
    const rB = await runProto(img, (fd, b) => { outB.push([fd, dec.decode(b)]); return b.length; }, {
        argv: ["/usr/bin/bash", "--noprofile", "--norc", "-c", "printf 'beta\\n'; exit 22"],
        env: ["PATH=/usr/bin", "HOME=/"],
        files: bashFiles,
        loadBias: 0x678900000000n,
    });
    assert.equal(rB.stopCode, 0);
    assert.equal(rB.exitStatus, 22);
    assert.deepEqual(outB, [[1, "beta\n"]]);

    // Same exact code path -> ZERO extra bytes read and ZERO extra rules derived across loadBias!
    // Wait: "alpha" vs "beta" executes the exact same Bash printf code path!
    assert.equal(rB.stats.bRead - bReadAfterA, 0, "Delta B_read == 0 across loadBias!");
    assert.equal(rB.stats.dRule - dRuleAfterA, 0, "Delta D_rule == 0 across loadBias!");
});

// ============================================================================
// Witness 9: Theorem A2 Obligation T5 — Dynamic SMC & Remap on Bound Hot Loop
//   9a: External write to physically distant PF 200 invalidates bound hot loop via I_phys
//   9b: In-loop guest store overwriting next insn on distant PF 200 bails out to Tier-0 IMMEDIATELY
//   9c: Zero-RAM-write remap VP 2 -> PF 201 invalidates bound hot loop via I_map
// ============================================================================
await test("Witness 9a/9b/9c: Theorem A2 T5 dynamic SMC & remap on bound cross-page hot loop (PF 7 & PF 200/201)", async () => {
    // 9a & 9c: Cross-page hot loop spanning VP 1 (PF 7) and VP 2 (PF 200)
    // At 0x1ffe (PF 7[0xffe..0xfff]) -> 0x2000 (PF 200[0..]):
    //   0x1ffe: add eax, 0x01000001  (05 01 00 00 01 -> 2B on PF 7: [05, 01], 3B on PF 200: [00, 00, 01])
    //   0x2003: dec ecx              (ff c9)
    //   0x2005: jnz 0x1ffe           (75 f7: 0x2007 - 9 = 0x1ffe)
    //   0x2007: mov edi, eax         (89 c7)
    //   0x2009: mov eax, 60; syscall (b8 3c 00 00 00 0f 05)
    {
        const { V } = await makePagedVm();
        V.mapPage(1, 7, 1, 1);
        V.mapPage(2, 200, 1, 1);
        loadBytes(V, 7, 0xffe, [0x05, 0x01]);
        loadBytes(V, 200, 0x000, [0x00, 0x00, 0x01, 0xff, 0xc9, 0x75, 0xf7, 0x89, 0xc7, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
        // Pre-populate PF 201 with immediate byte 0x02 at [0] (add eax, 0x01000201 -> low byte still +1, byte 1 +2)
        // Even simpler: make low byte of add on PF 200!
        // Put 2-byte NOP + 5-byte `add eax, 1` at 0x1fff (1B opcode 0x05 on PF 7[0xfff], 4B imm [01,00,00,00] on PF 200[0..3])!
        V.vmReset();
        V.mapPage(1, 7, 1, 1);
        V.mapPage(2, 200, 1, 1);
        loadBytes(V, 7, 0xfff, [0x05]); // 0x1fff: opcode of `add eax, imm32`
        loadBytes(V, 200, 0x000, [0x01, 0x00, 0x00, 0x00, 0xff, 0xc9, 0x75, 0xf7, 0x89, 0xc7, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
        loadBytes(V, 201, 0x000, [0x05, 0x00, 0x00, 0x00, 0xff, 0xc9, 0x75, 0xf7, 0x89, 0xc7, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);

        // Warm 1 iteration to populate spans, then bindHotLoop(0x1fff)
        V.setGpr(0, 0n); V.setGpr(1, 10n); V.setPc(0x1fffn);
        assert.equal(V.execRun(3), 1, "STOP_BUDGET after 1st iteration");
        const lid = V.bindHotLoop(0x1fffn);
        assert.ok(lid > 0 && V.hotLoopValid(lid) === 1, "bound cross-page hot loop");
        assert.equal(V.execRun(0), 0);
        assert.equal(V.exitStatus(), 10);
        assert.ok(Number(V.statLoopIters()) >= 9, "executed inside bound hot loop!");

        // 9a: External SMC writing PF 200[0] = 3 (790 KiB away from PF 7!)
        V.resetCounters();
        V.writePhysByte(200, 0, 3);
        assert.equal(V.hotLoopValid(lid), 0, "I_phys MUST immediately invalidate bound hot loop!");
        assert.equal(Number(V.statLoopInvs()), 1);
        assert.equal(Number(V.statUDep()), 1);
        V.setGpr(0, 0n); V.setGpr(1, 10n); V.setPc(0x1fffn);
        assert.equal(V.execRun(0), 0);
        assert.equal(V.exitStatus(), 30, "mutated distant PF 200 immediate observed (10 * 3 = 30)!");

        // 9c: Re-bind hot loop, then remap VP 2 -> PF 201 with ZERO RAM writes!
        const lid2 = V.bindHotLoop(0x1fffn);
        assert.ok(lid2 > 0 && V.hotLoopValid(lid2) === 1);
        V.resetCounters();
        V.mapPage(2, 201, 1, 1);
        assert.equal(Number(V.statTRange()), 0, "ZERO RAM writes during remap!");
        assert.equal(V.hotLoopValid(lid2), 0, "I_map MUST invalidate bound hot loop on remap!");
        assert.equal(Number(V.statLoopInvs()), 1);
        V.setGpr(0, 0n); V.setGpr(1, 10n); V.setPc(0x1fffn);
        assert.equal(V.execRun(0), 0);
        assert.equal(V.exitStatus(), 50, "remapped PF 201 body observed (10 * 5 = 50)!");
    }

    // 9b: In-loop guest store self-modifying the VERY NEXT instruction on distant PF 200!
    // Loop at 0x1ff8 (VP 1 / PF 7) crossing into 0x2000 (VP 2 / PF 200):
    //   0x1ff8: mov byte ptr [rdi], al   (88 07)           -> writes RAX low byte to [RDI] (initially dummy 0x5000; on iter 2 RDI=0x2000!)
    //   0x1ffa: inc eax                  (ff c0)           -> eax = 1, 2, ...
    //   0x1ffc: add rsi, rdx             (48 01 d6)        -> unused/filler to reach 0x1fff
    //   0x1fff: add ebx, imm32           (81 c3 [01 00 00 00]) -> 0x1fff=0x81, 0x2000=0xc3, 0x2001=imm32[0]=0x01!
    //   0x2005: dec ecx                  (ff c9)
    //   0x2007: jnz 0x1ff8               (75 ef: 0x2009 - 17 = 0x1ff8!)
    //   0x2009: mov edi, ebx; mov eax, 60; syscall
    // Every iteration stores `al` into `[rdi]`! We point `rdi` DIRECTLY to `0x2001` (imm32 low byte on PF 200!)
    // So:
    //   iter 1: al=1 -> overwrites PF 200[1] with 1 -> invalidates hot loop IMMEDIATELY before 0x1fff -> ebx += 1
    //   iter 2: al=2 -> overwrites PF 200[1] with 2 -> ebx += 2
    //   ...
    //   Wait: to execute INSIDE the bound hot loop first, start rdi at 0x2001 on iteration 1 after warming with dummy rdi=0x5000!
    {
        async function runInLoopSmc(bindLoop) {
            const { V } = await makePagedVm();
            V.mapPage(1, 7, 1, 1);
            V.mapPage(2, 200, 1, 1);
            V.mapPage(5, 50, 1, 0); // dummy writable page at 0x5000
            // 0x1ff8: mov [rdi], al (88 07)
            // 0x1ffa: add rdi, rdx  (48 01 d7)  (rdx advances rdi from 0x1fff to 0x2001!)
            // 0x1ffd: nop; nop      (90 90)
            // 0x1fff: add ebx, imm32 (81 c3 [01 00 00 00]) -> 0x1fff=81, 0x2000=c3, 0x2001=01..
            // 0x2005: inc eax       (ff c0)
            // 0x2007: dec ecx       (ff c9)
            // 0x2009: jnz 0x1ff8    (75 ed: 0x200b - 19 = 0x1ff8!)
            // 0x200b: mov edi, ebx; mov eax, 60; syscall
            loadBytes(V, 7, 0xff8, [0x88, 0x07, 0x48, 0x01, 0xd7, 0x90, 0x90, 0x81]);
            loadBytes(V, 200, 0x000, [0xc3, 0x01, 0x00, 0x00, 0x00, 0xff, 0xc0, 0xff, 0xc9, 0x75, 0xed,
                                      0x89, 0xdf, 0xb8, 60, 0, 0, 0, 0x0f, 0x05]);
            // Start with rdi = 0x2001 - 4 = 0x1ffd? Wait: 0x1ffd..0x2000 are code! Put a harmless ramp at 0x2001 - 4? No!
            // Write to 0x2005? No, start rdi = 0x2001 + 4 (0x2005 is code!). Start rdi = 0x2030, stride rdx = -16 (-0x10)?
            // Even cleaner: 0x2031 - 0x10 = 0x2021 (data on PF 200), - 0x10 = 0x2011? No, 0x2015 is end of code!
            // Start rdi = 0x2031, rdx = -0x10:
            //   iter 1 writes 0x2031 (data, al=5 -> unrelated write, hot loop stays VALID!)
            //   iter 2 writes 0x2021 (data, al=6 -> unrelated write, hot loop stays VALID!)
            //   iter 3 writes 0x2011 (WAIT: 0x2011 is inside `mov eax, 60`!)
            // Better: stride rdx = -0x20, start rdi = 0x2061:
            //   iter 1 writes 0x2061 (al=5, data) -> hot loop stays valid!
            //   iter 2 writes 0x2041 (al=6, data) -> hot loop stays valid!
            //   iter 3 writes 0x2021 (al=7, data) -> hot loop stays valid!
            //   iter 4 writes 0x2001 (al=8 -> OVERWRITES imm32 of `add ebx, 1` to `add ebx, 8` INSIDE THE HOT LOOP!)
            //   -> on iter 4 itself, `add ebx, imm32` executes AFTER the store, so it MUST add 8 (NOT stale 1)!
            //   iter 5 writes 0x1fe1 (al=9, data on PF 7) -> adds 8!
            V.setGpr(0, 5n);       // rax = 5
            V.setGpr(3, 0n);       // rbx = 0
            V.setGpr(1, 5n);       // rcx = 5 iterations
            V.setGpr(7, 0x2061n);  // rdi = 0x2061
            V.setGpr(2, BigInt.asUintN(64, -0x20n)); // rdx = -0x20
            V.setPc(0x1ff8n);
            if (bindLoop) {
                assert.equal(V.execRun(8), 1, "run 1 full iteration to populate spans");
                const lid = V.bindHotLoop(0x1ff8n);
                assert.ok(lid > 0 && V.hotLoopValid(lid) === 1);
                assert.equal(V.execRun(0), 0);
                assert.equal(V.hotLoopValid(lid), 0, "in-loop guest store MUST invalidate bound hot loop!");
                assert.equal(Number(V.statLoopInvs()), 1);
                assert.ok(Number(V.statLoopIters()) >= 3, "ran inside hot loop until SMC iteration!");
            } else {
                // Pure Tier-0 budget=1 reference!
                while (V.execRun(1) === 1) {}
            }
            return { exit: V.exitStatus(), rbx: V.getGpr(3), retired: Number(V.statRetired()) };
        }
        const ref = await runInLoopSmc(false);
        const jit = await runInLoopSmc(true);
        // Expected rbx: iter1(+1) + iter2(+1) + iter3(+1) + iter4(mutated to +8!) + iter5(+8) = 19!
        assert.equal(ref.exit, 19);
        assert.deepEqual(jit, ref, "in-loop SMC on bound hot loop MUST match budget=1 Tier-0 BIT-FOR-BIT!");
    }
});

console.log(`\nALL ${passed} PROOF 1 & PROOF 2 WITNESS TESTS PASSED!`);
