#!/usr/bin/env node
// Offline profile only. The Wasm engine is the independent reference, not the CPU.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const [wasmPath, sourcePath] = process.argv.slice(2);
if (!wasmPath || !sourcePath) throw Error('usage: node profile-reference.mjs sods.wasm exit.elf');
const pin = {
  program: 'fb0209df4ab379d143fe25c29ef1c46700d7aaa6e4603ad9345ea989cc7b01f4',
  source: 'fdfb706312c0925bcb697e744c2425a72b1efd77dcfca53206c90736bf1ddafa',
  object: 'bc927b42e203c565f489e129e1058998634a24980b9003bcd84c4359b6e297ed',
};
const sha = x => createHash('sha256').update(x).digest('hex');
const wasm = readFileSync(wasmPath), source = readFileSync(sourcePath);
assert.equal(sha(wasm), pin.program);
assert.equal(sha(source), pin.source);
function run(program, label) {
  const module = new WebAssembly.Module(program);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  const exports = new WebAssembly.Instance(module).exports;
  const initial=exports.memory.buffer.byteLength/65536;
  const p=exports.sods_alloc(source.length)>>>0;
  new Uint8Array(exports.memory.buffer).set(source,p);
  assert.equal(exports.sods_translate(p,source.length),0,label);
  const destination=exports.sods_output_ptr()>>>0, size=exports.sods_output_len()>>>0;
  assert.equal(size,3280,label);
  const mem = new Uint8Array(exports.memory.buffer);
  assert.equal(sha(mem.subarray(destination,destination + size)),pin.object,label);
  return { exports, memory:sha(mem), length:mem.length, initial };
}
const baseline = run(wasm, 'source binary');
function leb(n) {
  const bytes = [];
  while (n >= 128) { bytes.push(128 | (n & 127)); n = n >>> 7; }
  bytes.push(n);
  return Buffer.from(bytes);
}
function getLeb(p) {
  let v = 0, k = 0;
  do {
    const b = wasm[p++];
    if (b == null || k > 28) throw Error('bad LEB');
    v += (b & 127) * 2 ** k;
    if (b < 128) return [v, p];
    k += 7;
  } while (true);
}
const concat = Buffer.concat;
const byte = (...x) => Buffer.from(x);
function section(id, bytes) { return concat([byte(id), leb(bytes.length), bytes]); }
const str = name => concat([leb(Buffer.byteLength(name)), Buffer.from(name)]);
const counters = [], counterIndex = new Map(), stats = new Map(), functions = [];
function counter(name, category) {
  const key = category + ':' + name;
  if (counterIndex.has(key)) return counterIndex.get(key);
  const stat = { name, category, count: 0 };
  stats.set(key, stat);
  const index = counters.length;
  counters.push(stat);
  counterIndex.set(key, index);
  return index;
}
const bin = process.env.LLVM_OBJDUMP ?? 'llvm-objdump';
const lines = execFileSync(bin, ['-d','--no-show-raw-insn',wasmPath],
  { encoding: 'utf8', maxBuffer: 96 * 1024 * 1024 }).split('\n');
let current;
const records = [];
for (const line of lines) {
  const fn = /^([0-9a-f]+) <(.+)>:$/.exec(line);
  if (fn) {
    const address = parseInt(fn[1],16);
    if (fn[2] === 'CODE') continue;
    current = { name: fn[2], address, count: 0, index: counter(fn[2]+'@'+fn[1],'fn') };
    functions.push(current);
    continue;
  }
  const op = /^\s+([0-9a-f]+):\s+([a-z0-9_.]+)(?:\s|$)/.exec(line);
  if (!op) continue;
  const address = parseInt(op[1],16);
  assert(current && current.address < address, 'unmatched instruction offset');
  // LLVM calls generic opcode 0x1b f32.select; its Wasm semantics are untyped select.
  const name = wasm[address] === 0x1b ? 'select' : op[2];
  const index = counter(name,'op');
  records.push([address,index,current.count === 0 ? current.index : null]);
  current.count++;
  counters[index].count++;
}
let globals = 0, j = 0;
function bump(idx) {
  const g = leb(globals + idx);
  return concat([byte(0x23),g,byte(0x42,1,0x7c,0x24),g]);
}
function instrument(id, start, end) {
  if (id === 6) { // Globals. All original indices stay unchanged.
    let body; [globals, body] = getLeb(start);
    return concat([leb(globals+counters.length),wasm.subarray(body,end),
      ...counters.map(() => byte(0x7e,1,0x42,0,0x0b))]); // mutable i64=0
  }
  if (id === 7) { // Export private profile globals in the instrumented copy.
    const [n, body] = getLeb(start);
    return concat([leb(n+counters.length),wasm.subarray(body,end),
      ...counters.map((_c,k) => concat([str('__profile_'+k),byte(3),leb(globals+k)]))]);
  }
  if (id === 10) {
    const [n, body] = getLeb(start);
    assert.equal(n,functions.length);
    const out = [leb(n)];
    let p=body;
    for (let i=0; i<n; i++) {
      assert.equal(p,functions[i].address,'function offset disagrees between LLVM and section');
      const [len, fst] = getLeb(p);
      const stop = fst+len;
      const parts = [];
      let base = fst;
      for (; j<records.length && records[j][0]<stop; j++) {
        const [offset,k,entry] = records[j]; assert(offset >= base && offset < stop);
        parts.push(wasm.subarray(base,offset));
        if (entry != null) parts.push(bump(entry));
        parts.push(bump(k));
        base = offset;
      }
      parts.push(wasm.subarray(base,stop));
      const encoded = concat(parts);
      out.push(leb(encoded.length),encoded);
      p=stop;
    }
    assert.equal(j,records.length);
    assert.equal(p,end);
    return concat(out);
  }
  return wasm.subarray(start,end);
}
const chunks = [wasm.subarray(0,8)], sectionBytes = {};
for (let p=8; p<wasm.length;) {
  const id=wasm[p++], [length,start]=getLeb(p), end=start+length;
  assert(end<=wasm.length);
  p=end;
  if (id!==0) sectionBytes[id]=length;
  chunks.push(section(id,instrument(id,start,end)));
}
const profiled = run(concat(chunks),'instrumented copy');
assert.equal(profiled.memory,baseline.memory,'profile must preserve entire final memory');
const values = counters.map(({name,category,count},i) =>
  ({name,category,static:count,dynamic:Number(profiled.exports['__profile_'+i].value)}));
const ops = values.filter(x=>x.category==='op').sort((a,b)=>b.dynamic-a.dynamic);
const fn = values.filter(x=>x.category==='fn').sort((a,b)=>b.dynamic-a.dynamic);
const sum = (xs, key) => xs.reduce((a,b)=>a+b[key],0);
const nonread = ['memory.copy','memory.fill'];
const dynamic = ops.filter(x=>x.dynamic>0);
console.log(JSON.stringify({
  pin, size:wasm.length, initial_pages:baseline.initial, final_pages:baseline.length/65536,
  llvm_version:execFileSync(bin,['--version'],{ encoding:'utf8' }).split('\n')[1].trim(),
  node:process.version, v8:process.versions.v8, section_bytes:sectionBytes,
  unchanged_final_memory:baseline.memory,
  counts:{
    opcode_sites:sum(ops,'static'), opcode_families:ops.length,
    executions:sum(ops,'dynamic'), opcode_families_executed:dynamic.length,
    functions:fn.length, functions_executed:fn.filter(f=>f.dynamic).length,
    function_entries:sum(fn,'dynamic'),
    load_executions:sum(ops.filter(o=>/\.load/.test(o.name)),'dynamic'),
    store_executions:sum(ops.filter(o=>/\.store/.test(o.name)),'dynamic'),
    bulk_ops_executions:sum(ops.filter(o=>nonread.includes(o.name)),'dynamic'),
  },
  ops, fn,
},null,2));
