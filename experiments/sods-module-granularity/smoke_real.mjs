import { BUILD, fixture } from "./fixtures.mjs";
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";
import { openProto, admitElf, runProto } from "./host.mjs";


const rulesBytes = readFileSync(`${BUILD}/rules.wasm`);
const runnerBytes = readFileSync(`${BUILD}/runner.wasm`);
const busyboxBytes = readFileSync(fixture("SODS_BUSYBOX_ELF"));
const bashBytes = readFileSync(fixture("SODS_BASH_ELF"));
const bashFiles = JSON.parse(readFileSync(fixture("SODS_GRANTS_JSON"), "utf8"));

const dec = new TextDecoder();

const t0 = performance.now();
const engine = await openProto(rulesBytes, runnerBytes);
const openMs = performance.now() - t0;
console.log(`openProto: ${openMs.toFixed(2)} ms`);

async function runCase(label, img, argv, extra = {}) {
    const events = [];
    let firstMs = null;
    const start = performance.now();
    const res = await runProto(img, (fd, bytes) => {
        if (firstMs === null) firstMs = performance.now() - start;
        events.push([fd, dec.decode(bytes)]);
        return bytes.length;
    }, { argv, env: ["PATH=/usr/bin", "HOME=/"], realtimeMilliseconds: () => 1700000000000, ...extra });
    const totalMs = performance.now() - start;
    console.log(`\n=== ${label} ===`);
    console.log(`stopCode=${res.stopCode} exit=${res.exitStatus} fault=(vec=${res.faultVec} cr2=0x${res.faultCr2.toString(16)} rip=0x${res.faultRip.toString(16)})`);
    console.log(`wall=${totalMs.toFixed(2)} ms (firstWrite=${firstMs === null ? "n/a" : firstMs.toFixed(2) + " ms"})`);
    console.log(`events=${JSON.stringify(events)}`);
    console.log(`stats=${JSON.stringify(res.stats)}`);
    return res;
}

const tAdmitBb = performance.now();
const bbImg = await admitElf(engine, busyboxBytes);
console.log(`\nadmitElf(busybox): ${(performance.now() - tAdmitBb).toFixed(2)} ms`);

await runCase("BusyBox COLD (sh -c printf+stderr+exit37)", bbImg, [
    "sh", "-c", "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
]);
await runCase("BusyBox WARM (same image, fresh Runner)", bbImg, [
    "sh", "-c", "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
]);
await runCase("BusyBox RELOCATED (loadBias=0x612300000000)", bbImg, [
    "sh", "-c", "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
], { loadBias: 0x612300000000n });

const tAdmitBash = performance.now();
const bashImg = await admitElf(engine, bashBytes);
console.log(`\nadmitElf(bash): ${(performance.now() - tAdmitBash).toFixed(2)} ms`);

await runCase("Bash COLD (--noprofile --norc -c printf+stderr+exit37)", bashImg, [
    "/usr/bin/bash", "--noprofile", "--norc", "-c",
    "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
], { files: bashFiles });
await runCase("Bash WARM (same image, fresh Runner)", bashImg, [
    "/usr/bin/bash", "--noprofile", "--norc", "-c",
    "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
], { files: bashFiles });
await runCase("Bash RELOCATED (loadBias=0x623400000000)", bashImg, [
    "/usr/bin/bash", "--noprofile", "--norc", "-c",
    "printf 'one\\n'; printf 'two\\n' >&2; printf 'three\\n'; exit 37"
], { files: bashFiles, loadBias: 0x623400000000n });
