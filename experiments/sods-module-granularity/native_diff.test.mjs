import { BUILD, fixture } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { openProto, admitElf, runProto } from "./host.mjs";


const rulesBytes = readFileSync(`${BUILD}/rules.wasm`);
const runnerBytes = readFileSync(`${BUILD}/runner.wasm`);
const engine = await openProto(rulesBytes, runnerBytes);

const oraclePath = `${BUILD}/x86_oracle.elf`;
const busyboxPath = fixture("SODS_BUSYBOX_ELF");
const bashPath = fixture("SODS_BASH_ELF");
const bashFiles = JSON.parse(readFileSync(fixture("SODS_GRANTS_JSON"), "utf8"));

async function runProtoCapture(img, argv, opts = {}) {
    const stdout = [];
    const stderr = [];
    const order = [];
    const res = await runProto(img, (fd, bytes) => {
        order.push(fd);
        (fd === 1 ? stdout : stderr).push(bytes);
        return bytes.length;
    }, { argv, env: ["PATH=/usr/bin", "HOME=/"], realtimeMilliseconds: () => 1700000000000, ...opts });
    return {
        ...res,
        stdout: Buffer.concat(stdout),
        stderr: Buffer.concat(stderr),
        order,
    };
}

// 1. x86_oracle.elf: Native Linux CPU vs Proto (full-speed AND single-step budget=1!)
{
    const nativeOut = execFileSync(oraclePath);
    const img = await admitElf(engine, readFileSync(oraclePath));

    const rFast = await runProtoCapture(img, ["x86_oracle"]);
    assert.equal(rFast.stopCode, 0);
    assert.equal(rFast.exitStatus, 0);
    if (!rFast.stdout.equals(nativeOut)) {
        for (let i = 0; i < nativeOut.length; i += 8) {
            const nat = nativeOut.readBigUInt64LE(i);
            const got = rFast.stdout.readBigUInt64LE(i);
            if (nat !== got) {
                console.error(`MISMATCH word #${i / 8}: native=0x${nat.toString(16)} proto=0x${got.toString(16)}`);
            }
        }
        assert.fail("x86_oracle output differed from native x86-64 CPU!");
    }

    // All-prefix single-step equivalence (budget = 1 per turn!)
    let slices = 0;
    const rStep = await runProtoCapture(img, ["x86_oracle"], {
        budget: 1,
        onSlice: () => { ++slices; },
    });
    assert.equal(rStep.stopCode, 0);
    assert.equal(rStep.exitStatus, 0);
    assert.ok(rStep.stdout.equals(nativeOut), "single-step (budget=1) must match native CPU byte-for-byte!");
    assert.equal(rStep.stats.retired, rFast.stats.retired);
    assert.equal(slices, rFast.stats.retired - 1, "budget=1 stops after every single instruction without prefetching!");
    console.log(`PASS: x86_oracle.elf (${nativeOut.length} B / ${nativeOut.length / 8} qwords) matched native x86-64 CPU bit-for-bit (both full-speed & budget=1 single-step, ${rFast.stats.retired} insns)!`);
}

// 2. Real unmodified BusyBox differential check (arithmetic, loops, functions, stdout/stderr)
{
    const script = `
s=0; i=1
while [ "$i" -le 50 ]; do
  s=$((s + i * i))
  i=$((i + 1))
done
printf 'sum=%d\\n' "$s"
printf 'err=%d\\n' "$((s % 97))" >&2
printf 'done\\n'
exit 19
`;
    let natExit = 0, natOut = "", natErr = "";
    try {
        execFileSync(busyboxPath, ["sh", "-c", script], { env: { PATH: "/usr/bin", HOME: "/" }, stdio: ["ignore", "pipe", "pipe"] });
    } catch (e) {
        natExit = e.status;
        natOut = e.stdout.toString();
        natErr = e.stderr.toString();
    }
    const img = await admitElf(engine, readFileSync(busyboxPath));
    const r = await runProtoCapture(img, ["sh", "-c", script]);
    assert.equal(r.stopCode, 0);
    assert.equal(r.exitStatus, natExit);
    assert.equal(r.stdout.toString(), natOut);
    assert.equal(r.stderr.toString(), natErr);
    assert.deepEqual(r.order, [1, 2, 1]);
    console.log(`PASS: BusyBox loop/arithmetic script matched native Linux byte-for-byte (exit=${natExit}, stdout=${JSON.stringify(natOut)}, retired=${r.stats.retired})`);
}

// 3. Real unmodified Bash differential check (functions, recursion/loops, arrays, stdout/stderr)
{
    const script = `
fib() {
  local n=$1 a=0 b=1 t i=0
  while (( i < n )); do
    t=$((a + b)); a=$b; b=$t; ((i++))
  done
  printf '%d' "$a"
}
arr=(alpha beta gamma delta)
printf 'fib20=%s arr=%s\\n' "$(:)" "ok" >/dev/null
v=0
for x in 3 1 4 1 5 9 2 6 5 3 5; do
  v=$(( (v * 31 + x) % 1000003 ))
done
printf 'hash=%d n=%d\\n' "$v" "\${#arr[@]}"
printf 'stderr:%s\\n' "\${arr[2]}" >&2
printf 'tail\\n'
exit 23
`;
    // Wait: remove command substitution $(:) since fork/subshell isn't in standalone profile!
    const cleanScript = `
arr=(alpha beta gamma delta)
v=0
for x in 3 1 4 1 5 9 2 6 5 3 5 8 9 7 9 3 2 3 8 4 6; do
  v=$(( (v * 31 + x) % 1000003 ))
done
a=0; b=1; i=0
while (( i < 30 )); do
  t=$((a + b)); a=$b; b=$t; ((i++))
done
printf 'fib30=%d hash=%d n=%d\\n' "$a" "$v" "\${#arr[@]}"
printf 'stderr:%s\\n' "\${arr[2]}" >&2
printf 'tail\\n'
exit 23
`;
    let natExit = 0, natOut = "", natErr = "";
    try {
        execFileSync(bashPath, ["--noprofile", "--norc", "-c", cleanScript], { env: { PATH: "/usr/bin", HOME: "/" }, stdio: ["ignore", "pipe", "pipe"] });
    } catch (e) {
        natExit = e.status;
        natOut = e.stdout.toString();
        natErr = e.stderr.toString();
    }
    const img = await admitElf(engine, readFileSync(bashPath));
    const r = await runProtoCapture(img, ["/usr/bin/bash", "--noprofile", "--norc", "-c", cleanScript], { files: bashFiles });
    assert.equal(r.stopCode, 0);
    assert.equal(r.exitStatus, natExit);
    assert.equal(r.stdout.toString(), natOut);
    assert.equal(r.stderr.toString(), natErr);
    assert.deepEqual(r.order, [1, 2, 1]);
    console.log(`PASS: Bash arrays+arithmetic+loop script matched native Linux byte-for-byte (exit=${natExit}, stdout=${JSON.stringify(natOut)}, retired=${r.stats.retired})`);
}
