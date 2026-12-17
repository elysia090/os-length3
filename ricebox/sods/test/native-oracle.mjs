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
