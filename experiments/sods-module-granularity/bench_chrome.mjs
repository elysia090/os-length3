import { HERE, BUILD, REPO, TMP, fixture } from "./fixtures.mjs";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";


const sha = (b) => createHash("sha256").update(b).digest("hex");
const elf = readFileSync(fixture("SODS_BASH_ELF"));
const grants = readFileSync(fixture("SODS_GRANTS_JSON"));
const sodsWasm = readFileSync(fixture("SODS_BASELINE_WASM"));
const rulesWasm = readFileSync(`${BUILD}/rules.wasm`);
const runnerWasm = readFileSync(`${BUILD}/runner.wasm`);
const hostMjs = readFileSync(`${HERE}/host.mjs`);
const pageMjs = readFileSync(`${REPO}/ricebox/sods/test/timing/page.mjs`);
const baselineWorkerMjs = readFileSync(`${REPO}/ricebox/sods/test/timing/worker.mjs`);

const elfHash = sha(elf);
const grantsHash = sha(grants);
assert.equal(elfHash, "b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f");
assert.equal(grantsHash, "49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23");

const script = `printf '%s\\n' "$1"; printf 'err:%s\\n' "$1" >&2; printf 'post:%s\\n' "$1"; exit 37`;

const protoWorkerMjs = `
import { openProto, admitElf, runProto } from "/src/host.mjs";

const now = () => performance.now();
const loaded = now();
const hex = bytes => Array.from(new Uint8Array(bytes), b => b.toString(16).padStart(2, "0")).join("");
let image, files;

async function prepare(pins, stages) {
  stages.fetch = now();
  const [rules, runner, elf, grants] = await Promise.all(["/rules.wasm", "/runner.wasm", "/bash", "/grants"].map(async path => {
    const response = await fetch(path);
    if (!response.ok) throw Error(path + ": " + response.status);
    return new Uint8Array(await response.arrayBuffer());
  }));
  stages.fetched = now();
  const hashes = await Promise.all([rules, runner, elf, grants].map(async bytes =>
    hex(await crypto.subtle.digest("SHA-256", bytes))));
  if (hashes.some((hash, i) => hash !== pins[i])) throw Error("browser input SHA mismatch");
  stages.hashed = now();
  files = JSON.parse(new TextDecoder().decode(grants)).map(row =>
    row.bytes === undefined ? row : {...row, bytes: Uint8Array.from(row.bytes)});
  stages.open = now();
  const engine = await openProto(rules, runner);
  stages.translate = now();
  image = await admitElf(engine, elf);
  stages.ready = now();
}

self.onmessage = async ({data: {cold, nonce, pins, script}}) => {
  try {
    const stages = {loaded};
    if (cold) await prepare(pins, stages);
    const argv = ["bash", "--noprofile", "--norc", "-c", script, "sh", nonce];
    const output = [[], []], channels = [];
    stages.run = now();
    const res = await runProto(image, (fd, bytes) => {
      if (fd !== 1 && fd !== 2) throw Error("unexpected output fd: " + fd);
      const stream = output[fd - 1];
      if (bytes.length && channels.at(-1) !== fd) channels.push(fd);
      if (fd === 1 && bytes.length && stages.byte === undefined) stages.byte = now();
      stream.push(...bytes);
      if (fd === 1 && stages.line === undefined && stream.includes(10)) {
        stages.line = now();
        const line = String.fromCharCode(...stream.slice(0, stream.indexOf(10) + 1));
        if (line !== nonce + "\\n") throw Error("first stdout line did not come from this guest");
        postMessage({kind: "line", nonce});
      }
      return bytes.length;
    }, {argv, env: [], files});
    stages.exit = now();
    if (res.stopCode !== 0) throw Error("unexpected stopCode " + res.stopCode);
    postMessage({kind: "exit", nonce, code: res.exitStatus, output, channels, stages,
      endWork: res.stats, workerOrigin: performance.timeOrigin});
  } catch (error) {
    postMessage({error: String(error)});
  }
};
`;

function buildAssets(arm) {
    if (arm === "baseline") {
        const pins = [sha(sodsWasm), elfHash, grantsHash];
        const html = `<!doctype html><meta charset=utf-8><script type=application/json id=inputs>${JSON.stringify({ pins, script })}</script><script type=module src=/page.mjs></script>`;
        const files = new Map([
            ["/", html], ["/page.mjs", pageMjs], ["/worker.mjs", baselineWorkerMjs],
            ["/bash", elf], ["/grants", grants], ["/compiler.wasm", sodsWasm],
        ]);
        const srcDir = `${REPO}/ricebox/sods/src`;
        for (const n of readdirSync(srcDir).filter((n) => n.endsWith(".mjs"))) {
            files.set("/src/" + n, readFileSync(join(srcDir, n)));
        }
        return files;
    } else {
        const pins = [sha(rulesWasm), sha(runnerWasm), elfHash, grantsHash];
        const html = `<!doctype html><meta charset=utf-8><script type=application/json id=inputs>${JSON.stringify({ pins, script })}</script><script type=module src=/page.mjs></script>`;
        return new Map([
            ["/", html], ["/page.mjs", pageMjs], ["/worker.mjs", protoWorkerMjs],
            ["/bash", elf], ["/grants", grants], ["/rules.wasm", rulesWasm], ["/runner.wasm", runnerWasm],
            ["/src/host.mjs", hostMjs],
        ]);
    }
}

const chromePath = "chromium";
const ver = spawnSync(chromePath, ["--version"], { encoding: "utf8" });
console.log("Browser:", ver.stdout.trim());

const chromeFlags = [
    "--headless", "--no-first-run", "--no-default-browser-check", "--disable-dev-shm-usage",
    "--disable-gpu", "--disable-background-networking", "--disable-component-update",
    "--disable-crash-reporter", "--password-store=basic", "--no-sandbox",
];

function verify(guest) {
    const { nonce, output, code, channels } = guest;
    const stdout = Buffer.from(nonce + "\npost:" + nonce + "\n");
    const stderr = Buffer.from("err:" + nonce + "\n");
    assert.deepEqual([code, channels, ...output.map((b) => Buffer.from(b))], [37, [1, 2, 1], stdout, stderr]);
}

async function runTrial(arm) {
    const files = buildAssets(arm);
    const scratch = mkdtempSync(join(tmpdir(), "ch-"));
    const { promise, resolve, reject } = Promise.withResolvers();
    let child, timeout, diag = "";
    const server = createServer(async (req, res) => {
        try {
            const path = req.url;
            if (req.method === "GET" && files.has(path)) {
                const type = path === "/" ? "text/html" : path.endsWith(".mjs") ? "text/javascript" : "application/octet-stream";
                res.writeHead(200, {
                    "content-type": type, "cache-control": "no-store",
                    "content-security-policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'",
                }).end(files.get(path));
            } else if (req.method === "POST" && (path === "/line" || path === "/done")) {
                const chunks = [];
                for await (const c of req) chunks.push(c);
                const data = JSON.parse(Buffer.concat(chunks));
                res.end();
                if (path === "/done") resolve(data);
            } else {
                res.writeHead(404).end();
            }
        } catch (e) { res.destroy(); reject(e); }
    });
    try {
        server.listen(0, "127.0.0.1");
        await once(server, "listening");
        const port = server.address().port;
        child = spawn(chromePath, [...chromeFlags, "--user-data-dir=" + join(scratch, "p"), `http://127.0.0.1:${port}/`], {
            env: { ...process.env, TMPDIR: scratch, TEMP: scratch, TMP: scratch },
            stdio: ["ignore", "ignore", "pipe"],
        });
        child.stderr.on("data", (d) => { diag = (diag + d).slice(-2000); });
        child.once("error", reject);
        child.once("exit", (c, s) => reject(Error(`Chrome exited early: ${c}/${s} ${diag}`)));
        timeout = setTimeout(() => reject(Error(`Chrome timed out: ${diag}`)), 20000);
        const result = await promise;
        if (result.error) throw Error(result.error);
        verify(result.cold);
        verify(result.warm);
        const c = result.cold, w = result.warm;
        return {
            prepMs: c.stages.ready - c.stages.open,
            runToLine: c.stages.line - c.stages.run,
            runToExit: c.stages.exit - c.stages.run,
            workerToLine: c.pageLine - c.start,
            workerToExit: c.pageExit - c.start,
            warmToLine: w.pageLine - w.start,
            warmToExit: w.pageExit - w.start,
            warmRunMs: w.stages.exit - w.stages.run,
        };
    } finally {
        clearTimeout(timeout);
        if (child?.pid && child.exitCode === null) child.kill("SIGKILL");
        server.close();
        rmSync(scratch, { recursive: true, force: true });
    }
}

const median = (a) => [...a].sort((x, y) => x - y)[Math.floor(a.length / 2)];
const TRIALS = 3;
const results = { baseline: [], proto: [] };

for (let i = 0; i < TRIALS; ++i) {
    const order = i % 2 === 0 ? ["baseline", "proto"] : ["proto", "baseline"];
    for (const arm of order) {
        const r = await runTrial(arm);
        results[arm].push(r);
        console.log(`trial ${i + 1} [${arm.padEnd(8)}]: prep=${r.prepMs.toFixed(1)}ms | coldRun=${r.runToExit.toFixed(1)}ms (line=${r.runToLine.toFixed(1)}ms) | workerToExit=${r.workerToExit.toFixed(1)}ms | warmRun=${r.warmRunMs.toFixed(1)}ms (warmToExit=${r.warmToExit.toFixed(1)}ms)`);
    }
}

console.log("\n=== CHROMIUM DEDICATED WORKER MEDIAN (Pinned Bash, 3 interleaved trials) ===");
for (const k of ["prepMs", "runToLine", "runToExit", "workerToLine", "workerToExit", "warmRunMs", "warmToLine", "warmToExit"]) {
    const b = median(results.baseline.map((r) => r[k]));
    const p = median(results.proto.map((r) => r[k]));
    console.log(`  ${k.padEnd(14)}: baseline=${b.toFixed(2).padStart(7)} ms | proto=${p.toFixed(2).padStart(7)} ms | speedup=${(b / p).toFixed(2)}x`);
}
