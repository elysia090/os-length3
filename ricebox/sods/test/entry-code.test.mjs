// Compare real Linux processes, the independent Wasm root and both resident
// routes. The decoder below reads only Wasm framing and control instructions.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {open, openDirect, openFixed, run} from '../src/index.mjs';
import {instantiate} from '../src/engine.mjs';
import {assemble, guest, halt, translator} from './runtime/native-oracle.mjs';

const compiler = await WebAssembly.compile(translator);
const translate = await open(compiler);
const fixed = await openFixed(compiler);
const direct = await openDirect(compiler);
const opts = n => ({argv: Array(n).fill('guest'), env: [], randomBytes: new Uint8Array(16)});
const silent = () => assert.fail('unexpected guest I/O');

function reader(bytes) {
  let at = 0;
  function byte() {
    assert.ok(at < bytes.length);
    return bytes[at++];
  }
  function leb() {
    let value = 0, shift = 0, b;
    do {
      b = byte();
      value |= (b & 127) << shift;
      shift += 7;
    } while (b & 128);
    return value >>> 0;
  }
  function blob() {
    const length = leb();
    assert.ok(at + length <= bytes.length);
    return bytes.subarray(at, at += length);
  }
  return {byte, leb, blob, more: () => at < bytes.length};
}

function control(image, expectedLaps = 0, helpers = 0) {
  const input = reader(image.bytes.subarray(8));
  let code;
  while (input.more()) {
    const tag = input.byte(), payload = input.blob();
    if (tag === 10) code = reader(payload);
  }
  const n = code.leb() - helpers, first = n - image.entry.emitted;
  // Exactly one imported function, io.write. No interpreter, decoder or
  // branch-selector callback is provided by JavaScript.
  const edges = [], laps = [], calls = new Set();
  for (let i = 0; i < n; i++) {
    const body = code.blob();
    if (i < first) continue;
    const r = reader(body);
    for (let j = r.leb(); j; j--) { r.leb(); r.byte(); }
    while (r.more()) {
      const op = r.byte();
      if (op === 0x12) {
        const to = r.leb() - 1;
        assert.ok(to >= first && to < n, 'static tail target in initial code');
        edges.push([i - first, to - first]);
      } else if (op === 0x10) {
        const to = r.leb() - 1;
        if (to >= n) calls.add(to);
      } else if (op === 0x03) {
        assert.equal(r.byte(), 0x40);
        laps.push(i - first);
      } else if (op === 0x0d) {
        r.leb();
      } else if (op >= 0x28 && op <= 0x3e) {
        r.leb(); r.leb();
      } else if ([0x04, 0x20, 0x21, 0x22, 0x41, 0x42].includes(op)) {
        r.leb();
      } else {
        assert.ok(op === 0x0b || op === 0x0f || op === 0x1b || (op >= 0x45 && op <= 0xc4),
          'no indirect dispatch or in-body decoding loop: ' + op.toString(16));
      }
    }
  }
  for (let i = 0; i < helpers; i++) {
    assert.ok(calls.delete(n + i), 'private call uses the relocated function index');
    code.blob();
  }
  assert.equal(calls.size, 0);
  assert.ok(!code.more());
  assert.equal(edges.length, image.entry.edges);
  assert.equal(laps.length, expectedLaps);
  assert.equal(new Set(laps).size, laps.length, 'one bulk loop per branch');
  for (const id of laps) assert.ok(edges.some(([from, to]) => from === id && to < from));
  return edges;
}

function raw(module, argc, sink) {
  const e = new WebAssembly.Instance(module, {io: {write(fd, p, n) {
    return sink(fd, new Uint8Array(e.memory.buffer, p >>> 0, n >>> 0));
  }}}).exports;
  const p = e.strings(6 * argc) >>> 0;
  new Uint8Array(e.memory.buffer, p, 6 * argc).set(new TextEncoder().encode('guest\0'.repeat(argc)));
  new Uint32Array(e.memory.buffer, e.lengths.value >>> 0, argc).fill(5);
  return {status: e.run(argc, 0, argc * 6, 0n, 0n), e};
}

test('singletons and both overlapping starts are directly linked for every launch', async t => {
  const fixture = assemble(guest(`mov (%rsp),%edi
    cmp $1,%edi
    jne inner
    whole: .byte 0xb8
    inner: .byte 0xb8,37,0,0,0x90
    mov %eax,%edi
    and $255,%edi
    ${halt}`));
  const singleton = translate(assemble(guest('nop; ud2')).elf);
  assert.equal(singleton.entry.emitted, 1);
  assert.deepEqual(control(singleton), []);
  const image = translate(fixture.elf), compact = fixed(fixture.elf);
  assert.deepEqual(compact.bytes, image.bytes);
  assert.deepEqual(compact.entry, image.entry);
  assert.equal(image.entry.starts, 10);
  assert.equal(image.entry.emitted, 9);
  const edges = control(image);
  assert.deepEqual(edges.filter(([from]) => from === 2), [[2, 4], [2, 3]]);
  assert.ok(edges.some(([from, to]) => from === 3 && to === 5));
  assert.ok(edges.some(([from, to]) => from === 4 && to === 6));
  const m = await image.module();
  assert.deepEqual(WebAssembly.Module.imports(m), [{kind:'function', module:'io', name:'write'}]);
  const Original = WebAssembly.Instance, owners = [], peers = [];
  t.mock.method(WebAssembly, 'Instance', function(module, imports) {
    const machine = new Original(module, imports);
    if (imports?.entry) peers.push(module);
    if (imports?.io && machine.exports.sods_run) owners.push(machine.exports);
    return machine;
  });
  for (const n of [1, 2, 1, 2]) {
    const native = spawnSync(fixture.file, opts(n).argv.slice(1), {argv0:'guest',env:{}});
    assert.equal(native.signal, null);
    assert.equal(native.status, n === 1 ? 184 : 37);
    for (const route of [image, compact, image.bytes, m, 'direct', 'bare']) {
      const i = owners.length;
      const status = route === 'bare' ? raw(m, n, silent).status
        : route === 'direct' ? await direct(fixture.elf, silent, opts(n))
        : await run(route, silent, opts(n));
      assert.equal(status, native.status);
      assert.equal(owners.length, i + 1);
      const e = owners[i];
      assert.equal(e.sods_work(2), 0n, 'no execution decoder');
      assert.equal(e.sods_work(20), 0n, 'no dynamic emission');
      assert.equal(e.sods_work(34), 1n, 'one direct call spans the whole prefix');
      assert.equal(e.sods_work(35), n === 1 ? 8n : 7n);
      assert.equal(e.sods_work(0), e.sods_work(35) + 1n);
    }
  }
  assert.equal(peers.length, 8);
  assert.equal(peers[0], peers[2], 'same compact object across owners');
  assert.equal(new Set(owners.map(e => e.memory)).size, owners.length);
});

test('a long bare loop tail-calls its own header; finite cuts agree with the CPU', async () => {
  const f = assemble(guest('mov $150000,%ecx; xor %edi,%edi; again: inc %edi; dec %ecx; jnz again; ' + halt));
  const native = spawnSync(f.file, [], {env:{}});
  assert.equal(native.status, 150000 & 255);
  const image = translate(f.elf), m = await image.module();
  assert.ok(control(image).some(([i, j]) => j < i));
  const {status, e} = raw(m, 1, silent);
  assert.equal(status, native.status);
  assert.equal(e.sods_work(2), 0n);
  assert.equal(e.sods_work(34), (450003n + 8191n) / 8192n);
  assert.equal(e.sods_work(35), 450003n);
  const a = instantiate(m, silent), b = instantiate(m, silent);
  a.start(opts(1)); a.enableEntry(); b.start(opts(1));
  for (const grant of [0, 1, 1, 1, 1, 1, 0, 2, 3, 7, 63, 64, 8191, 8192, 8193]) {
    let need = BigInt(grant);
    const stop = a.run(grant);
    assert.equal(stop.code, 0);
    while (need > 0n) {
      const before = b.work().units, result = b.run(Number(need));
      assert.ok(result.code === 0 || result.code === 6);
      need -= b.work().units - before;
    }
    assert.deepEqual(a.context(), b.context());
    assert.equal(a.entryWork().retired, b.work().retired);
    assert.equal(a.work().decoded, 0n);
  }
});

test('unselected faults are inert, a selected read fails before retirement, and owner bytes matter', async () => {
  const f = assemble(guest(`mov (%rsp),%edi; cmp $1,%edi; je good
    xor %eax,%eax
    mov (%rax),%ecx
    good: mov $37,%edi; ${halt}`));
  const image = translate(f.elf), m = await image.module();
  assert.equal(raw(m, 1, silent).status, 37);
  await assert.rejects(run(image, silent, opts(2)), /stopped \(2\)/);
  const a = instantiate(m, silent), b = instantiate(m, silent);
  a.start(opts(2)); a.enableEntry(); b.start(opts(2));
  assert.deepEqual(a.run(63), b.run(63));
  assert.deepEqual(a.context(), b.context());
  assert.equal(a.entryWork().retired, 4n);
  assert.equal(a.work().retired, 4n);
  assert.equal(a.work().units, 5n);

  const peer = translate(assemble(guest('mov $37,%edi; ' + halt)).elf);
  const module = await peer.module();
  const e = new WebAssembly.Instance(module,{io:{write:silent}}).exports;
  const p = e.address(e.sods_pc(), 5n, 1);
  assert.notEqual(p, -1);
  new Uint8Array(e.memory.buffer, p >>> 0, 5)[1] = 73;
  const s = e.strings(2);
  new Uint8Array(e.memory.buffer, s, 2).set([120,0]);
  new Uint32Array(e.memory.buffer,e.lengths.value,1)[0]=1;
  assert.equal(e.run(1,0,2,0n,0n), 73);
  assert.equal(e.sods_work(35), 0n);
  assert.equal(raw(module, 1, silent).status, 37);
});

test('a rejected raw start preserves its binding for one corrected launch', async () => {
  const m = await translate(assemble(guest('mov $37,%edi; ' + halt)).elf).module();
  const e = new WebAssembly.Instance(m, {io: {write: silent}}).exports;
  function start(s) {
    const p = e.strings(5);
    new Uint8Array(e.memory.buffer, p, 5).set(new TextEncoder().encode(s + '\0'));
    new Uint32Array(e.memory.buffer, e.lengths.value, 1)[0] = 4;
    return e.run(1, 0, 5, 0n, 0n);
  }
  assert.throws(() => start('ab\0c'), WebAssembly.RuntimeError);
  assert.deepEqual([e.sods_work(10), e.sods_work(34)], [0n, 0n]);
  assert.equal(start('abcd'), 37);
  assert.deepEqual([e.sods_work(10), e.sods_work(34)], [3n, 1n]);
  assert.throws(() => start('abcd'), WebAssembly.RuntimeError);
  assert.deepEqual([e.sods_work(10), e.sods_work(34)], [3n, 1n]);
});

test('an entry countdown spans the entire authorized arithmetic chain at every length', async () => {
  for (const n of [64, 65, 96, 128, 129, 512]) {
    const dec = n % 2 ? '%ecx' : '%rcx';
    const f = assemble(guest(`mov $19,%ecx; mov $23,%eax
      again: .rept ${n - 3}
        add %rbx,%rax
      .endr
      sub $7,%rbx
      dec ${dec}; jnz again
      mov %eax,%edi; ${halt}`));
    const image = translate(f.elf);
    control(image, 1);
    const m = await image.module();
    const native = spawnSync(f.file, [], {env: {}});
    assert.equal(native.signal, null);
    assert.equal(raw(m, 1, silent).status, native.status);
    const owner = instantiate(m, silent), reference = instantiate(m, silent);
    owner.start(opts(1)); owner.enableEntry(); reference.start(opts(1));
    for (const q of [2, n - 1, 1, n, 2 * n + 1, n - 2, 0, 7 * n + 1]) {
      assert.equal(owner.run(q).code, 0);
      let left = BigInt(q);
      while (left) {
        const before = reference.work().units;
        const stop = reference.run(Number(left));
        assert.ok(stop.code === 0 || stop.code === 6);
        left -= reference.work().units - before;
      }
      assert.deepEqual(owner.context(), reference.context());
      assert.equal(owner.entryWork().retired, reference.work().retired);
    }
  }
});

test('overlapping JNZs and repeated suffixes neither hide nor duplicate a real countdown', async () => {
  // The untaken path starts a JNZ inside the ADD immediate. It points to
  // the same header as the closing JNZ, but is not on its sequential path.
  const f = assemble(guest(`mov $9,%ecx; mov $17,%eax; test %ecx,%ecx; jz inside
    header: addq $1,%rax
    second: .byte 0x48,0x05
    inside: .byte 0x75,0xf8,0x90,0x90
    dec %ecx; jnz header
    .rept 32
      jnz header
      jnz second
    .endr
    mov %eax,%edi; ${halt}`));
  const image = translate(f.elf);
  control(image, 1);
  const native = spawnSync(f.file, [], {env: {}});
  assert.equal(native.signal, null);
  assert.equal(raw(await image.module(), 1, silent).status, native.status);
  assert.equal(await direct(f.elf, silent, opts(1)), native.status);
});

test('private countdown bodies are keyed by registers and width, never the immediate', async () => {
  const f = assemble(guest(`xor %eax,%eax; xor %edi,%edi; mov $23,%ecx
    a: add $7,%rdi; dec %ecx; jnz a
    mov $11,%ecx
    b: sub $5,%rdi; dec %ecx; jnz b
    mov $3,%ecx
    c: add $2,%rdi; dec %rcx; jnz c
    mov $8,%edx
    d: add $3,%rdi; dec %edx; jnz d
    mov $13,%edx
    e: add $5,%rax; dec %edx; jnz e
    add %eax,%edi; ${halt}`));
  const image = translate(f.elf);
  control(image, 0, 4);
  const native = spawnSync(f.file, [], {env: {}});
  assert.equal(native.signal, null);
  assert.equal(raw(await image.module(), 1, silent).status, native.status);
  assert.equal(await direct(f.elf, silent, opts(1)), native.status);
});
