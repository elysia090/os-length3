/* Optional independent engine for the published import-free compiler ABI. */
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";

const [, , wasm, input, object] = process.argv;
const bytes = readFileSync(wasm);
assert.equal(createHash("sha256").update(bytes).digest("hex"),
  "866a98fb650e78fceb3292a567ac17ef69b74a7c1b6feaef01ef441c629589b7");
const mod = new WebAssembly.Module(bytes);
assert.deepEqual(WebAssembly.Module.imports(mod), []);
const api = new WebAssembly.Instance(mod).exports;
const source = readFileSync(input);
new Uint8Array(api.memory.buffer).set(source, api.compiler_input());
const n = api.compiler_run(source.length);
assert.ok(n > 0);
writeFileSync(object, new Uint8Array(api.memory.buffer, api.compiler_output(), n));
