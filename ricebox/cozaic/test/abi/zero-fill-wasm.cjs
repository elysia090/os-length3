'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

assert.equal(process.argv.length, 4, 'usage: node zero-fill-wasm.cjs COZAIC_WASM NATIVE_RESULTS');
const [wasm, out] = process.argv.slice(2);
const mod = new WebAssembly.Module(fs.readFileSync(wasm));
assert.deepEqual(WebAssembly.Module.imports(mod), []);
const {exports: e} = new WebAssembly.Instance(mod);
const mem = new Uint8Array(e.memory.buffer);
const utf8 = new TextDecoder();
const read = (file) => fs.readFileSync(path.join(out, file));
const string = (p) => utf8.decode(mem.subarray(p,mem.indexOf(0,p)));

function compile(leaf) {
    const name = Buffer.from(leaf);
    mem.set(name,e.pp_root());
    assert.equal(e.pp_begin_hosted(name.length,1),1);
    const src = read(leaf);
    assert(src.length <= e.pp_limit());
    mem.set(src,e.pp_dst());
    assert.equal(e.pp_feed(src.length),2);
    const n = e.compiler_run_hosted(e.pp_size());
    if (n > 0) return Buffer.from(mem.subarray(e.compiler_output(),e.compiler_output()+n));
    e.pp_locate(e.compiler_error_at());
    return Buffer.from(`${string(e.pp_file())}:${e.pp_line()}:${e.pp_col()}: error: ${string(e.compiler_error())}\n`);
}

const positives = ['zero-fill','virtual-edge','unchanged'];
const rejects = fs.readdirSync(out).filter(name => name.endsWith('.stderr'));
const held = compile('zero-fill.c');
for (const name of rejects) {
    assert.deepEqual(compile(name.replace('.stderr','.c')),read(name),name);
    for (const input of positives)
        assert.deepEqual(compile(input+'.c'),read(input+'.o'),input);
    assert.deepEqual(held,read('zero-fill.o'),'the old owned output must remain unchanged');
    assert.equal(e.memory.buffer,mem.buffer,'the large virtual sizes are not memory.grow requests');
}
console.log(`PASS ${positives.length*rejects.length} byte-identical ELF outputs, ${rejects.length} native diagnostic matches, zero imports`);
