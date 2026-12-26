import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { after } from "node:test";
import { open, run } from "../src/index.mjs";

const directory = mkdtempSync(join(tmpdir(), "sods-elf-"));
after(() => rmSync(directory, { recursive: true, force: true }));
export const translator = readFileSync(process.env.SODS_WASM);
export const translate = await open(translator);
let serial = 0;

export function assemble(contents, script, linkFlags = []) {
  const file = join(directory, String(++serial));
  writeFileSync(file + ".s", contents);
  execFileSync("as", ["--64", "-o", file + ".o", file + ".s"]);
  if (script) writeFileSync(file + ".ld", script);
  execFileSync("ld", ["-m", "elf_x86_64", "--build-id=none",
    ...linkFlags, ...(script ? ["-T", file + ".ld"] : []), "-o", file, file + ".o"]);
  return { file, elf: readFileSync(file) };
}
export function guest(body, data = "") {
  return ".global _start\n.text\n_start:\n" + body + "\n ud2\n" + data + "\n";
}
export const halt = "mov $60,%eax\n syscall";
// Raw register/memory witnesses supply explicit reproducible entropy. Ordinary
// launches use run() and its production entropy path, including the browser.
export const startWitness = (api, argc, envc, size) => api.run(argc, envc, size, 0n, 0n);
export const principal = assemble(readFileSync(fileURLToPath(new URL("guest.s", import.meta.url)), "utf8"));

export async function compare(fixture, invocation) {
  const options = invocation ? {
    argv0: invocation.argv[0],
    env: Object.fromEntries(invocation.env.map(s => [s.slice(0,s.indexOf("=")),s.slice(s.indexOf("=")+1)])),
  } : {};
  const native = spawnSync(fixture.file, invocation?.argv.slice(1) ?? [], { timeout: 5000, ...options });
  assert.ifError(native.error);
  assert.equal(native.signal, null);
  const binary = translate(fixture.elf);
  const output = [[], []];
  const status = await run(binary.bytes, (fd, bytes) => {
    output[fd - 1].push(Buffer.from(bytes));
    return bytes.length;
  }, invocation);
  assert.equal(status, native.status);
  assert.deepEqual(Buffer.concat(output[0]), native.stdout);
  assert.deepEqual(Buffer.concat(output[1]), native.stderr);
  return { ...binary, status, output };
}

/** A program ends here as it does on Linux: with the same status and output,
 * or with a stop where Linux delivers a fatal signal. */
export async function agrees(fixture, invocation) {
  const native = spawnSync(fixture.file, invocation?.argv.slice(1) ?? [], {timeout: 5000,
    ...(invocation && {argv0: invocation.argv[0], env: {}})});
  assert.ifError(native.error);
  if (native.signal === null) return (await compare(fixture, invocation)).status;
  const output = [[], []];
  await assert.rejects(run(translate(fixture.elf).bytes, (fd, bytes) => {
    output[fd - 1].push(Buffer.from(bytes));
    return bytes.length;
  }, invocation), WebAssembly.RuntimeError);
  assert.deepEqual(output.map(chunks => Buffer.concat(chunks)), [native.stdout, native.stderr]);
  return native.signal;
}

/** Guest bytes of a stopped raw process, through its own page map. Each
 * page of the range must grant the access. */
export function guestBytes(api, address, length, access = 4) {
  const bytes = Buffer.alloc(length);
  for (let done = 0; done < length;) {
    const at = BigInt(address) + BigInt(done);
    const n = Math.min(length - done, 4096 - Number(at & 4095n));
    const offset = api.address(at, BigInt(n), access);
    assert.notEqual(offset, -1, `guest address 0x${at.toString(16)}`);
    bytes.set(new Uint8Array(api.memory.buffer, offset, n), done);
    done += n;
  }
  return bytes;
}

/** The two halves of an XMM register of a stopped raw process. */
export const xmm = (api, register) =>
  [0, 1].map(half => BigInt.asUintN(64, api.sods_context_word(20 + 2 * register + half)));
