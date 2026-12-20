// Compare real Linux processes, the independent Wasm root and both resident
// routes. The decoder below reads only Wasm framing and control instructions.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync, spawnSync} from 'node:child_process';
import type {ProgramImage} from '../src/sdk/index.ts';
import type {Bytes, OutputSink} from '../src/sdk/contracts.ts';
import {
  mockInstance, wasmMemory, wasmNumber, wasmWord,
} from './runtime/startup-observation.ts';

import {open, openDirect, openFixed, run} from '../src/sdk/index.ts';
import {instantiate} from '../src/sdk/engine.ts';
import {assemble, guest, halt, translator} from './runtime/native-oracle.ts';

const compiler = await WebAssembly.compile(translator);
const translate = await open(compiler);
const fixed = await openFixed(compiler);
const direct = await openDirect(compiler);
const opts = (n: number) => ({argv: Array(n).fill('guest'), env: [], randomBytes: new Uint8Array(16)});
const silent = () => assert.fail('unexpected guest I/O');

function reader(bytes: Bytes) {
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

function control(image: ProgramImage, expectedLaps = 0, helpers = 0) {
  const input = reader(image.bytes.subarray(8));
  let code: ReturnType<typeof reader> | undefined;
  while (input.more()) {
    const tag = input.byte(), payload = input.blob();
    if (tag === 10) code = reader(payload);
  }
  assert(code, 'program has a Wasm code section');
  const entry = preparedEntry(image);
  const n = code.leb() - helpers, first = n - entry.emitted;
  // Exactly one imported function, io.write. No interpreter, decoder or
  // branch-selector callback is provided by JavaScript.
  const edges: [number, number][] = [], laps: number[] = [], calls = new Set<number>();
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
  assert.equal(edges.length, entry.edges);
  assert.equal(laps.length, expectedLaps);
  assert.equal(new Set(laps).size, laps.length, 'one bulk loop per branch');
  for (const id of laps) assert.ok(edges.some(([from, to]) => from === id && to < from));
  return edges;
}

function preparedEntry(image: ProgramImage) {
  assert(image.entry, 'expected the portable entry plan');
  return image.entry;
}

function argvLengths(e: WebAssembly.Exports) {
  const lengths = e.lengths;
  assert(lengths instanceof WebAssembly.Global && typeof lengths.value === 'number',
    'expected the raw argument-length address');
  return lengths.value >>> 0;
}

function raw(module: WebAssembly.Module, argc: number, sink: OutputSink) {
  const e = new WebAssembly.Instance(module, {io: {write(fd: number, p: number, n: number) {
    return sink(fd, new Uint8Array(wasmMemory(e).buffer, p >>> 0, n >>> 0));
  }}}).exports;
  const memory = wasmMemory(e);
  const p = wasmNumber(e, 'strings', 6 * argc) >>> 0;
  new Uint8Array(memory.buffer, p, 6 * argc).set(new TextEncoder().encode('guest\0'.repeat(argc)));
  new Uint32Array(memory.buffer, argvLengths(e), argc).fill(5);
  return {status: wasmNumber(e, 'run', argc, 0, argc * 6, 0n, 0n), e};
}

interface DirectCut extends ReturnType<typeof observeCPU> {
  pc: bigint;
  code: number;
}
function observeCPU(e: WebAssembly.Exports) {
  return {
    next: wasmWord(e, 'sods_pc'), flags: wasmWord(e, 'sods_flags'),
    rax: wasmWord(e, 'sods_register', 0), rdi: wasmWord(e, 'sods_register', 7),
    units: wasmWord(e, 'sods_work', 10), retired: wasmWord(e, 'sods_work', 0),
  };
}
function addressOf(elf: string, label: string) {
  const symbols = execFileSync('nm', ['-n', elf], {encoding:'utf8'});
  const entry = symbols.split('\n').map(line => line.trim().split(/\s+/)).find(row => row[2] === label);
  assert(entry, `missing instruction label ${label}`);
  return BigInt('0x' + entry[0]);
}

test('portable entries bind once and Direct reaches both overlapping instruction starts', async t => {
  const fixture = assemble(guest(`mov (%rsp),%edi
    cmp $1,%edi
    jne inner
    whole: .byte 0xb8
    inner: .byte 0xb8,37,0,0,0x90
    mov %eax,%edi
    and $255,%edi
    ${halt}`));
  const singleton = translate(assemble(guest('nop; ud2')).elf);
  assert.equal(preparedEntry(singleton).emitted, 1);
  assert.deepEqual(control(singleton), []);
  const image = translate(fixture.elf), compact = fixed(fixture.elf);
  assert.deepEqual(compact.bytes, image.bytes);
  assert.deepEqual(compact.entry, image.entry);
  assert.equal(preparedEntry(image).starts, 10);
  assert.equal(preparedEntry(image).emitted, 9);
  const edges = control(image);
  assert.deepEqual(edges.filter(([from]) => from === 2), [[2, 4], [2, 3]]);
  assert.ok(edges.some(([from, to]) => from === 3 && to === 5));
  assert.ok(edges.some(([from, to]) => from === 4 && to === 6));
  const m = await image.module();
  assert.deepEqual(WebAssembly.Module.imports(m), [{kind:'function', module:'io', name:'write'}]);
  const owners: WebAssembly.Exports[] = [], peers: WebAssembly.Module[] = [];
  const cuts: DirectCut[] = [];
  let directLaunch = false, singleStep = false;
  mockInstance(t, (module, imports, instantiate) => {
    const machine = instantiate();
    const e = machine.exports;
    if (imports?.entry) peers.push(module);
    if (imports?.io && typeof e.sods_run === 'function') owners.push(e);
    if (!directLaunch || typeof e.sods_prepare_direct_v1 !== 'function') return machine;
    return {exports: {
      ...e,
      sods_entry_packet() { assert.fail('Direct reads no eager entry packet'); },
      sods_entry_bind() { assert.fail('Direct binds no eager entry peer'); },
      sods_run_snapshot(grant: number, cooperative: number, writer: number) {
        if (!singleStep) return wasmNumber(e, 'sods_run_snapshot', grant, cooperative, writer);
        const pc = wasmWord(e, 'sods_pc');
        const code = wasmNumber(e, 'sods_run_snapshot', Math.min(grant, 1), cooperative, writer);
        cuts.push({pc, code, ...observeCPU(e)});
        return code;
      },
    }};
  });
  for (const n of [1, 2, 1, 2]) {
    const native = spawnSync(fixture.file, opts(n).argv.slice(1), {argv0:'guest',env:{}});
    assert.equal(native.signal, null);
    assert.equal(native.status, n === 1 ? 184 : 37);
    let reference: ReturnType<typeof observeCPU> | undefined;
    const retired = n === 1 ? 9n : 8n;
    for (const route of [image, compact, image.bytes, m, 'direct', 'bare'] as const) {
      const i = owners.length, before = peers.length;
      directLaunch = route === 'direct';
      const status = route === 'bare' ? raw(m, n, silent).status
        : route === 'direct' ? await direct(fixture.elf, silent, opts(n))
        : await run(route, silent, opts(n));
      directLaunch = false;
      assert.equal(status, native.status);
      assert.equal(owners.length, i + 1);
      const e = owners[i], position = observeCPU(e);
      assert.equal(position.retired, retired);
      assert.equal(position.units, retired);
      assert.equal(wasmWord(e, 'sods_work', 20), 0n, 'no dynamic emission');
      reference ??= position;
      assert.deepEqual(position, reference, 'same CPU result at exit');
      const decoded = wasmWord(e, 'sods_work', 2);
      if (route === 'direct') {
        assert.equal(peers.length, before, 'no eager peer in this normal Direct launch');
        // Demand decodes are real work. Track them separately from the guest
        // retirements; portable roots below still guarantee zero redecodes.
        t.diagnostic(`Direct argc=${n}, decoded=${decoded}, retired=${retired}`);
      } else {
        assert.equal(decoded, 0n, 'no execution decoder on an already linked portable root');
        assert.equal(wasmWord(e, 'sods_work', 34), 1n, 'one portable call spans the whole prefix');
        assert.equal(wasmWord(e, 'sods_work', 35), retired - 1n);
      }
    }
  }
  assert.equal(peers.length, 4, 'only the four Fixed launches instantiate a peer');
  assert.equal(new Set(peers).size, 1, 'the same compact object is shared by all Fixed owners');
  assert.equal(new Set(owners.map(wasmMemory)).size, owners.length);

  // Cut the actual Direct owner after each instruction, including on both
  // sides of the overlapping starts; use the portable CPU at the same cut,
  // not a decoder-count proxy, as the architectural reference.
  for (const n of [1, 2]) {
    cuts.length = 0;
    singleStep = directLaunch = true;
    assert.equal(await direct(fixture.elf, silent, opts(n)), n === 1 ? 184 : 37);
    singleStep = directLaunch = false;
    const reference = instantiate(m, silent);
    reference.start(opts(n));
    reference.enableEntry();
    assert.equal(cuts.length, n === 1 ? 9 : 8);
    for (const [offset, actual] of cuts.entries()) {
      const pc = reference.context().pc;
      const stop = reference.run(1, true);
      const state = reference.context();
      assert.deepEqual(actual, {
        pc, code: stop.code, next: state.pc, flags: state.rflags,
        rax: reference.register(0), rdi: reference.register(7),
        units: reference.work().units, retired: reference.work().retired,
      });
      assert.equal(actual.retired, BigInt(offset + 1));
    }
    const branch = addressOf(fixture.file, n === 1 ? 'whole' : 'inner');
    const unselected = addressOf(fixture.file, n === 1 ? 'inner' : 'whole');
    assert(cuts.some(cut => cut.pc === branch), 'reached the selected real instruction address');
    assert(!cuts.some(cut => cut.pc === unselected), 'did not run the overlapping alternative');
  }
});

test('a long bare loop tail-calls its own header; finite cuts agree with the CPU', async () => {
  const f = assemble(guest('mov $150000,%ecx; xor %edi,%edi; again: inc %edi; dec %ecx; jnz again; ' + halt));
  const native = spawnSync(f.file, [], {env:{}});
  assert.equal(native.status, 150000 & 255);
  const image = translate(f.elf), m = await image.module();
  assert.ok(control(image).some(([i, j]) => j < i));
  const {status, e} = raw(m, 1, silent);
  assert.equal(status, native.status);
  assert.equal(wasmWord(e, 'sods_work', 2), 0n);
  assert.equal(wasmWord(e, 'sods_work', 34), 1n, 'the synchronous owner submits the whole interval once');
  assert.equal(wasmWord(e, 'sods_work', 35), 450003n);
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
  const p = wasmNumber(e, 'address', wasmWord(e, 'sods_pc'), 5n, 1);
  assert.notEqual(p, -1);
  new Uint8Array(wasmMemory(e).buffer, p >>> 0, 5)[1] = 73;
  const s = wasmNumber(e, 'strings', 2);
  new Uint8Array(wasmMemory(e).buffer, s, 2).set([120,0]);
  new Uint32Array(wasmMemory(e).buffer, argvLengths(e), 1)[0]=1;
  assert.equal(wasmNumber(e, 'run', 1,0,2,0n,0n), 73);
  assert.equal(wasmWord(e, 'sods_work', 35), 0n);
  assert.equal(raw(module, 1, silent).status, 37);
});

test('a rejected raw start preserves its binding for one corrected launch', async () => {
  const m = await translate(assemble(guest('mov $37,%edi; ' + halt)).elf).module();
  const e = new WebAssembly.Instance(m, {io: {write: silent}}).exports;
  function start(s: string) {
    const p = wasmNumber(e, 'strings', 5);
    new Uint8Array(wasmMemory(e).buffer, p, 5).set(new TextEncoder().encode(s + '\0'));
    new Uint32Array(wasmMemory(e).buffer, argvLengths(e), 1)[0] = 4;
    return wasmNumber(e, 'run', 1, 0, 5, 0n, 0n);
  }
  assert.throws(() => start('ab\0c'), WebAssembly.RuntimeError);
  assert.deepEqual([wasmWord(e, 'sods_work', 10), wasmWord(e, 'sods_work', 34)], [0n, 0n]);
  assert.equal(start('abcd'), 37);
  assert.deepEqual([wasmWord(e, 'sods_work', 10), wasmWord(e, 'sods_work', 34)], [3n, 1n]);
  assert.throws(() => start('abcd'), WebAssembly.RuntimeError);
  assert.deepEqual([wasmWord(e, 'sods_work', 10), wasmWord(e, 'sods_work', 34)], [3n, 1n]);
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
