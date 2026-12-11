import {open, run} from "/src/index.mjs";

const now = () => performance.now();
const loaded = now();
const hex = bytes => Array.from(new Uint8Array(bytes), b => b.toString(16).padStart(2, "0")).join("");
let image;

async function prepare(pins, stages) {
  stages.fetch = now();
  const [wasm, elf, grants] = await Promise.all(["/compiler.wasm", "/bash", "/grants"].map(async path => {
    const response = await fetch(path);
    if (!response.ok) throw Error(path + ": " + response.status);
    return new Uint8Array(await response.arrayBuffer());
  }));
  stages.fetched = now();
  const hashes = await Promise.all([wasm, elf, grants].map(async bytes =>
    hex(await crypto.subtle.digest("SHA-256", bytes))));
  if (hashes.some((hash, i) => hash !== pins[i])) throw Error("browser input SHA mismatch");
  stages.hashed = now();
  const files = JSON.parse(new TextDecoder().decode(grants)).map(row =>
    row.bytes === undefined ? row : {...row, bytes: Uint8Array.from(row.bytes)});
  stages.open = now();
  const translate = await open(wasm);
  stages.translate = now();
  image = translate(elf, {files});
  stages.module = now();
  await image.module();
  stages.ready = now();
}

self.onmessage = async ({data: {cold, nonce, pins, script}}) => {
  try {
    const stages = {loaded};
    if (cold) await prepare(pins, stages);
    const argv = ["bash", "--noprofile", "--norc", "-c", script, "sh", nonce];
    const output = [[], []], channels = [];
    let firstWork;
    stages.run = now();
    const code = await run(image, (fd, bytes) => {
      if (fd !== 1 && fd !== 2) throw Error("unexpected output fd: " + fd);
      const stream = output[fd - 1];
      if (stream.length + bytes.length > 128) throw Error("unexpected shell output");
      if (bytes.length && channels.at(-1) !== fd) channels.push(fd);
      if (fd === 1 && bytes.length && stages.byte === undefined) stages.byte = now();
      stream.push(...bytes);
      if (fd === 1 && stages.line === undefined && stream.includes(10)) {
        stages.line = now();
        const line = String.fromCharCode(...stream.slice(0, stream.indexOf(10) + 1));
        if (line !== nonce + "\n") throw Error("first stdout line did not come from this guest");
        postMessage({kind: "line", nonce});
        firstWork = image.work;
      }
      return bytes.length;
    }, {argv, env: []});
    stages.exit = now();
    postMessage({kind: "exit", nonce, code, output, channels, stages, firstWork,
      endWork: image.work, workerOrigin: performance.timeOrigin});
  } catch (error) {
    postMessage({error: String(error)});
  }
};
