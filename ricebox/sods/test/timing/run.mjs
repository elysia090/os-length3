// Two standalone Sods builds, identical unmodified Bash. Nothing is installed or downloaded.
import assert from "node:assert/strict";
import {spawn, spawnSync} from "node:child_process";
import {createHash} from "node:crypto";
import {once} from "node:events";
import {readFileSync, readdirSync, mkdtempSync, rmSync} from "node:fs";
import {createServer} from "node:http";
import {cpus, release, tmpdir} from "node:os";
import {isAbsolute, join} from "node:path";
import {parseArgs} from "node:util";

const fields = ["elf", "grants", "before-src", "before-wasm", "after-src", "after-wasm"];
const {values} = parseArgs({options: {...Object.fromEntries([...fields, "chrome"].map(k => [k, {type: "string"}])),
  smoke: {type: "boolean"}, help: {type: "boolean"}}});
const usage = "node test/timing/run.mjs " + fields.map(k => "--" + k + " /absolute/path").join(" ") +
  " [--chrome /path/to/chrome] [--smoke]";
if (values.help) { console.log(usage); process.exit(0); }
if (!fields.every(k => values[k] && isAbsolute(values[k]))) throw Error(usage);

const read = readFileSync, sha = bytes => createHash("sha256").update(bytes).digest("hex");
const local = name => read(new URL(name, import.meta.url));
const elf = read(values.elf), grants = read(values.grants);
const elfHash = sha(elf), grantsHash = sha(grants);
assert.equal(elfHash, "b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f", "not the pinned Bash");
assert.equal(grantsHash, "49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23", "not the pinned Bash namespace");
const script = `printf '%s\\n' "$1"; printf 'err:%s\\n' "$1" >&2; printf 'post:%s\\n' "$1"; exit 37`;
const requested = values.chrome ?? process.env.CHROMIUM;
function findChrome() {
  for (const path of requested ? [requested] : ["google-chrome-stable", "google-chrome", "chromium", "chromium-browser"]) {
    const info = spawnSync(path, ["--version"], {timeout: 3000, encoding: "utf8"});
    if (info.status === 0) return {path, version: info.stdout.trim()};
  }
  throw Error("Chrome not found; supply --chrome /path/to/chrome");
}
const chrome = findChrome();
const native = process.platform === "linux" && process.arch === "x64";
const emit = object => console.log(JSON.stringify(object));
const flags = ["--headless", "--no-first-run", "--no-default-browser-check", "--disable-dev-shm-usage",
  "--disable-gpu", "--disable-background-networking", "--disable-component-update", "--disable-crash-reporter",
  "--password-store=basic"];

function assets(arm) {
  const src = values[arm + "-src"], wasm = read(values[arm + "-wasm"]);
  const pins = [sha(wasm), elfHash, grantsHash];
  const html = `<!doctype html><meta charset=utf-8><script type=application/json id=inputs>${JSON.stringify({pins, script})}</script><script type=module src=/page.mjs></script>`;
  const files = new Map([["/", html], ["/page.mjs", local("page.mjs")], ["/worker.mjs", local("worker.mjs")],
    ["/bash", elf], ["/grants", grants], ["/compiler.wasm", wasm]]);
  for (const n of readdirSync(src).filter(n => n.endsWith(".mjs"))) files.set("/src/" + n, read(join(src, n)));
  if (!files.has("/src/index.mjs")) throw Error(src + ": missing public index.mjs");
  return {files, pins};
}
const arms = {before: assets("before"), after: assets("after")};

function verify(guest) {
  const {nonce, output, code, channels, stages} = guest;
  assert.match(nonce, /^[0-9a-f]{24}$/);
  assert.ok(stages.byte <= stages.line && stages.line <= stages.exit);
  const stdout = Buffer.from(nonce + "\npost:" + nonce + "\n"), stderr = Buffer.from("err:" + nonce + "\n");
  assert.deepEqual([code, channels, ...output.map(b => Buffer.from(b))], [37, [1, 2, 1], stdout, stderr]);
  if (native) {
    const result = spawnSync(values.elf, ["--noprofile", "--norc", "-c", script, "sh", nonce],
      {argv0: "bash", env: {}, timeout: 3000});
    assert.ifError(result.error);
    assert.deepEqual([result.status, result.stdout, result.stderr], [37, stdout, stderr]);
  }
}

async function trial(arm) {
  const {files} = arms[arm], served = new Set(), scratch = mkdtempSync(join(tmpdir(), "sc-"));
  const {promise, resolve, reject} = Promise.withResolvers();
  let marker, child, timeout, diagnostics = "";
  const server = createServer(async (req, res) => {
    try {
      const host = "127.0.0.1:" + server.address().port, path = req.url;
      if (req.headers.host !== host) { res.writeHead(400).end(); return; }
      if (req.method === "GET" && files.has(path)) {
        served.add(path);
        const type = path === "/" ? "text/html" : path.endsWith(".mjs") ? "text/javascript" : "application/octet-stream";
        res.writeHead(200, {"content-type": type, "cache-control": "no-store", "content-security-policy":
          "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'"}).end(files.get(path));
      } else if (req.method === "POST" && req.headers.origin === "http://" + host && ["/line", "/done"].includes(path)) {
        const at = performance.now(), chunks = [];
        let size = 0;
        for await (const chunk of req) {
          if ((size += chunk.length) > 65536) throw Error("oversized measurement receipt");
          chunks.push(chunk);
        }
        const data = JSON.parse(Buffer.concat(chunks));
        res.end();
        if (path === "/line") { assert.equal(marker, undefined); marker = {at, nonce: data.nonce}; }
        else resolve(data);
      } else res.writeHead(404).end();
    } catch (error) { res.destroy(); reject(error); }
  });
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const start = performance.now();
    child = spawn(chrome.path, [...flags, "--user-data-dir=" + join(scratch, "profile"), "http://127.0.0.1:" + server.address().port],
      {env: {...process.env, TMPDIR: scratch, TEMP: scratch, TMP: scratch}, detached: true, stdio: ["ignore", "ignore", "pipe"]});
    child.stderr.on("data", b => { diagnostics = (diagnostics + b).slice(-2000); });
    child.once("error", reject);
    child.once("exit", (code, signal) => reject(Error("Chrome exited before report: " + [code, signal, diagnostics])));
    timeout = setTimeout(() => reject(Error("Chrome timed out: " + diagnostics)), 18000);
    const result = await promise;
    if (result.error) throw Error(result.error);
    const {cold, warm, pageOrigin} = result;
    assert.equal(marker?.nonce, cold.nonce);
    assert.notEqual(cold.nonce, warm.nonce);
    const s = cold.stages;
    const ms = {chromeToFirstLine: marker.at - start, navigationToLine: cold.pageLine,
      workerToModuleLoad: cold.workerOrigin - pageOrigin + s.loaded - cold.start,
      workerToReady: cold.workerOrigin - pageOrigin + s.ready - cold.start,
      workerToLine: cold.pageLine - cold.start, runToFirstByte: s.byte - s.run, runToLine: s.line - s.run,
      workerToExit: cold.pageExit - cold.start, warmToLine: warm.pageLine - warm.start, warmToExit: warm.pageExit - warm.start};
    const modules = Object.fromEntries([...served].filter(path => path.startsWith("/src/")).sort().map(path => [path, sha(files.get(path))]));
    return {ms, modules, ...result};
  } finally {
    clearTimeout(timeout);
    if (child?.pid && child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      try { process.kill(process.platform === "win32" ? child.pid : -child.pid, "SIGKILL"); }
      catch (error) { if (error.code !== "ESRCH") throw error; }
      await exited;
    }
    server.closeAllConnections(); server.close();
    rmSync(scratch, {recursive: true, force: true, maxRetries: 3, retryDelay: 100});
  }
}

// Keep all five adjacent pairs; never retry or discard a slower arm.
const pairs = ["before after", "after before", "before after", "after before", "after before"];
if (values.smoke) pairs.length = 1;
emit({type: "protocol", scope: "standalone unmodified Bash, not Linux boot or interactive PS1", pairs,
  compiler: {before: arms.before.pins[0], after: arms.after.pins[0]}, elfHash, grantsHash,
  harness: Object.fromEntries(["run.mjs", "page.mjs", "worker.mjs"].map(n => [n, sha(local(n))])),
  platform: process.platform + "/" + process.arch, release: release(), cpu: cpus()[0]?.model, node: process.version, chrome: chrome.version,
  nativeOracle: native ? "pinned Linux x86-64 ELF" : "unavailable; expected byte contract only"});
const rows = [];
for (const [pair, order] of pairs.entries()) {
  const times = {};
  for (const arm of order.split(" ")) {
    try {
      const receipt = await trial(arm);
      verify(receipt.cold); verify(receipt.warm); // All native execution is outside timed windows.
      times[arm] = receipt.ms;
      emit({type: "trial", pair: pair + 1, arm, ...receipt});
    } catch (error) {
      emit({type: "failure", pair: pair + 1, arm, error: String(error)}); throw error;
    }
  }
  rows.push(times);
}
const median = a => a.toSorted((x, y) => x - y)[Math.floor(a.length / 2)];
const metrics = {};
for (const name of Object.keys(rows[0].before)) {
  const before = rows.map(r => r.before[name]), after = rows.map(r => r.after[name]);
  const saved = before.map((b, i) => b - after[i]);
  metrics[name] = {beforeMs: median(before), afterMs: median(after), pairedSavingsMs: saved,
    medianSavingMs: median(saved), afterWins: saved.filter(ms => ms > 0).length};
}
emit(values.smoke ? {type: "smoke", pairs: 1, result: "both arms verified; no speed inference"} :
  {type: "summary", pairs: rows.length, metrics});
