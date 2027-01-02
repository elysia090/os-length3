'use strict';
// Compile every .c file of a directory with the native compiler and with the
// Wasm module, and require the same object or the same diagnostic from both.
//
//     node hosts.cjs COZAIC COZAIC_WASM DIRECTORY
const {spawnSync} = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const [native, wasm, directory] = process.argv.slice(2);
if (!directory) throw Error('usage: node hosts.cjs COZAIC COZAIC_WASM DIRECTORY');
const module_ = new WebAssembly.Module(fs.readFileSync(wasm));
if (WebAssembly.Module.imports(module_).length) throw Error('the module has imports');
const {exports: e} = new WebAssembly.Instance(module_);
const memory = new Uint8Array(e.memory.buffer);
const text = at => new TextDecoder().decode(memory.subarray(at, memory.indexOf(0, at)));

function compile(name, source) {
    const root = Buffer.from(name);
    memory.set(root, e.pp_root());
    if (e.pp_begin_hosted(root.length, 1) !== 1) return text(e.pp_error());
    if (source.length > e.pp_limit()) return 'too large';
    memory.set(source, e.pp_dst());
    const state = e.pp_feed(source.length);
    if (state !== 2) return state === 1 ? 'needs an include' : text(e.pp_error());
    const size = e.compiler_run_hosted(e.pp_size());
    if (size > 0) return Buffer.from(memory.subarray(e.compiler_output(), e.compiler_output() + size));
    e.pp_locate(e.compiler_error_at());
    return `${text(e.pp_file())}:${e.pp_line()}:${e.pp_col()}: error: ${text(e.compiler_error())}\n`;
}

const output = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'cozaic-hosts-')), 'unit.o');
let objects = 0, diagnostics = 0, preprocessing = 0, different = 0;
for (const name of fs.readdirSync(directory).filter(f => f.endsWith('.c')).sort()) {
    const built = spawnSync(path.resolve(native), ['--target=x86_64-linux-musl', '-c', name, '-o', output],
                            {cwd: directory});
    let here;
    try {
        here = compile(name, fs.readFileSync(path.join(directory, name)));
    } catch (error) {
        console.log(`${name}: the module stopped: ${error}`);
        different++;
        continue;
    }
    const expected = built.status === 0 ? fs.readFileSync(output) : built.stderr.toString();
    if (typeof here === 'string' && typeof expected === 'string' && !here.includes(': error: ')) preprocessing++;
    else if (typeof here === typeof expected && (typeof here === 'string' ? here === expected : here.equals(expected)))
        typeof here === 'string' ? diagnostics++ : objects++;
    else {
        different++;
        console.log(`${name}: ${typeof here === 'string' ? here.trim() : 'object'} but natively ` +
                    `${typeof expected === 'string' ? expected.trim() : 'object'}`);
    }
}
fs.rmSync(path.dirname(output), {recursive: true});
console.log(`${objects} equal objects, ${diagnostics} equal diagnostics, ` +
            `${preprocessing} stopped by both preprocessors, ${different} different`);
process.exitCode = different ? 1 : 0;
