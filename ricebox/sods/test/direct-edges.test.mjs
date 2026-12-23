import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {open, run} from '../src/index.mjs';
import {assemble, instantiate, module, report16} from './runtime/support.mjs';
import {bootDirect} from './runtime/branch-dag/direct-owner.mjs';

const translate = await open(await readFile(process.env.SODS_WASM));
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const silent = () => assert.fail('unexpected I/O');
const forward = 'test $1,%ecx; jz even; inc %edi; even: add $3,%edi';
// The two MOVs have distinct immediates. One ends in a NOP, the other
// consumes that byte and joins at ADD. Landing on either MOV must work.
const overlap = `test $1,%ecx; jz inside
whole: .byte 0xb8
inside: .byte 0xb8,0x25,0,0,0x90
add %eax,%edi`;
const loop = (body, n) => `mov $${n},%ecx; lea handler(%rip),%r11; jmp *%r11
handler: xor %edi,%edi
header: ${body}
dec %ecx; jnz header
mov %edi,%eax; mov %ecx,%ebx
${report16}`;

test('linked direct edges and overlapping starts emit once across multiple grants and owners', async () => {
  for (const [body, emitted] of [[forward, 10], [overlap, 12]]) {
    for (const n of [8, 100000]) {
      const f = await assemble(loop(body, n));
      assert.equal(f.native.status, 37);
      assert.equal(f.native.stdout.length, 16);
      if (body === overlap) assert.equal(f.symbols.get('whole') + 1n, f.symbols.get('inside'));
      const image = translate(f.bytes);
      const launch = async () => {
        const streams = [[], []];
        const status = await run(image, (fd, bytes) => {
          streams[fd - 1].push(Buffer.from(bytes));
          return bytes.length;
        }, options);
        assert.equal(status, 37);
        assert.deepEqual(Buffer.concat(streams[0]), f.native.stdout);
        assert.deepEqual(Buffer.concat(streams[1]), f.native.stderr);
      };
      await launch();
      const first = {...image.work};
      assert.equal(first.units, 1);
      assert.equal(first.compiled, 1);
      assert.equal(first.emitted, emitted);
      await Promise.all([launch(), launch()]);
      for (const key of ['decoded', 'emitted', 'units', 'compiled']) {
        assert.equal(image.work[key], first[key], key);
      }
      assert.equal(image.work.links, 3);
    }
  }
});

async function enter(engine, f) {
  engine.load(f.bytes);
  engine.linkedEntries();
  assert.equal(engine.run(3).code, 0);
  assert.equal(engine.run(1).code, 6);
  assert.ok(WebAssembly.validate(engine.pendingModule()));
  assert.ok(await engine.compilePending());
}

test('an interior cut resumes the same checked version and never retires a prefix twice', async () => {
  for (const body of [forward, overlap, 'add value(%rip),%edi']) {
    const f = await assemble(loop(body, 100000) + '\n.section .rodata\nvalue: .long 3');
    const generated = instantiate(module, silent), resident = instantiate(module, silent);
    await enter(generated, f);
    resident.load(f.bytes);
    assert.equal(resident.run(3).code, 0);
    const entry = f.symbols.get('handler'), version = generated.entry(entry);
    const before = generated.work();
    assert.equal(version.generation, 1n);
    let retired = 0n, calls = 0n;
    for (const grant of [0, ...Array(16).fill(1), 8191, 0, 8192, 8193, 1, 2, 3]) {
      assert.equal(generated.run(grant).code, 0);
      retired += BigInt(grant);
      if (grant) calls++;
      // Ignore hot offers in the reference, not instructions or cut points.
      while (resident.work().retired < retired + 3n) {
        const at = resident.work().retired;
        const stop = resident.run(Number(retired + 3n - at));
        assert.ok(stop.code === 0 || stop.code === 6);
        assert.ok(resident.work().retired > at);
      }
      assert.deepEqual(generated.context(), resident.context());
      assert.deepEqual(generated.entry(entry), version);
      const work = generated.work();
      assert.equal(work.retired, retired + 3n);
      assert.equal(work.units, resident.work().units);
      assert.equal(work.compiledRetired, retired);
      assert.equal(work.compiledEntries, calls);
      for (const key of ['decoded', 'fetched', 'regionBuilds', 'emittedInstructions']) {
        assert.equal(work[key], before[key], key);
      }
    }
  }
});

test('a new owner at the same addresses discards an old budget cut and its code', async () => {
  const engine = instantiate(module, silent);
  const a = await assemble(loop(forward, 100000));
  const b = await assemble(loop(forward.replace('$3', '$7'), 100000));
  assert.equal(a.symbols.get('header'), b.symbols.get('header'));
  await enter(engine, a);
  assert.equal(engine.run(4).code, 0);
  assert.equal(engine.register(7), 3n);
  await enter(engine, b);
  assert.equal(engine.run(4).code, 0);
  assert.equal(engine.register(7), 7n);
});

test('a permission change requires a fresh binding for the same overlapping starts', async () => {
  const f = await assemble(`xor %ebx,%ebx
mov $10000,%ecx; lea worker(%rip),%r11; call *%r11
add %edi,%ebx
lea worker(%rip),%rdi; mov $4096,%esi
mov $1,%edx; mov $10,%eax; syscall; test %eax,%eax; jne failed
mov $5,%edx; mov $10,%eax; syscall; test %eax,%eax; jne failed
mov $10000,%ecx; lea worker(%rip),%r11; call *%r11
mov %edi,%eax
${report16}
failed: mov $1,%edi; mov $60,%eax; syscall
.balign 4096
worker: xor %edi,%edi
header: ${overlap}
dec %ecx; jnz header; ret`);
  assert.equal(f.native.status, 37);
  const output = [];
  const engine = instantiate(module, (fd, bytes) => {
    assert.equal(fd, 1);
    output.push(Buffer.from(bytes));
    return bytes.length;
  });
  engine.load(f.bytes);
  engine.linkedEntries();
  const worker = f.symbols.get('worker'), versions = [];
  let stop;
  for (let i = 0; i < 40; i++) {
    stop = engine.run(8192);
    if (stop.code === 6) {
      assert.ok(await engine.compilePending());
      if (stop.pc === worker) versions.push(engine.entry(worker));
    } else if (stop.code !== 0) break;
  }
  assert.equal(stop.exit, 37);
  assert.deepEqual(Buffer.concat(output), f.native.stdout);
  assert.deepEqual(versions.map(v => v.generation), [1n, 2n]);
  assert.notEqual(versions[0].artifact, versions[1].artifact);
  assert.ok(engine.work().dependencyChecks > 0n);
});

const diamond = (n, arm) => `xor %edi,%edi; mov $${n},%ecx
lea header(%rip),%r11; jmp *%r11
header: test $1,%ecx; jz even
inc %edi; jmp tail
even: ${arm}
tail: dec %ecx; jnz header
mov %edi,%eax; mov %ecx,%ebx
${report16}
.section .rodata
amount: .long 2`;

test('a taken arm after JMP shares its tail, including at interior grant cuts', async () => {
  for (const arm of ['add $2,%edi', 'add amount(%rip),%edi']) {
    const f = await assemble(diamond(100000, arm));
    assert.equal(f.native.status, 37);
    assert.equal(f.native.stdout.readBigUInt64LE(), 150000n);
    const image = translate(f.bytes);
    const launch = async () => {
      const output = [];
      const status = await run(image, (fd, bytes) => {
        assert.equal(fd, 1);
        output.push(Buffer.from(bytes));
        return bytes.length;
      }, options);
      assert.equal(status, 37);
      assert.deepEqual(Buffer.concat(output), f.native.stdout);
    };
    await launch();
    const first = {...image.work};
    assert.equal(first.units, 1);
    // Both arms plus a single copy of DEC, JNZ and the three report operations.
    assert.equal(first.emitted, 10);
    assert.equal(first.compiled, 1);
    await Promise.all([launch(), launch()]);
    for (const key of ['decoded', 'emitted', 'units', 'compiled']) {
      assert.equal(image.work[key], first[key], key);
    }
    assert.equal(image.work.links, 3);

    const generated = instantiate(module, silent), resident = instantiate(module, silent);
    for (const owner of [generated, resident]) owner.load(f.bytes);
    generated.linkedEntries();
    for (const owner of [generated, resident]) assert.equal(owner.run(4).code, 0);
    assert.equal(generated.run(1).code, 6);
    assert.equal(await generated.compilePending(), true);
    assert.equal(generated.work().emittedInstructions, 10n);
    const entry = f.symbols.get('header'), version = generated.entry(entry);
    let calls = 0n;
    for (const grant of [0, ...Array(24).fill(1), 8191, 0, 8192, 8193]) {
      assert.equal(generated.run(grant).code, 0);
      const target = generated.work().retired;
      assert.equal(target, resident.work().retired + BigInt(grant));
      while (resident.work().retired < target) {
        const before = resident.work().retired;
        const stop = resident.run(Number(target - before));
        assert.ok(stop.code === 0 || stop.code === 6);
        assert.ok(resident.work().retired > before);
      }
      assert.deepEqual(generated.context(), resident.context());
      assert.deepEqual(generated.entry(entry), version);
      if (grant) calls++;
      assert.equal(generated.work().compiledEntries, calls);
      assert.equal(generated.work().compiledRetired, target - 4n);
      assert.equal(generated.work().regionBuilds, 1n);
    }
  }
});

test('an unconditional jump to the following byte still binds its separate placement', async () => {
  const f = await assemble(`lea first(%rip),%r11; jmp *%r11
first: mov $36,%edi; jmp next
next: inc %edi; mov $60,%eax; syscall`);
  assert.equal(f.native.status, 37);
  const image = translate(f.bytes);
  assert.equal(await run(image, silent, options), 37);
  assert.equal(image.work.units, 2);
  assert.equal(image.work.links, 2);
  assert.equal(image.work.emitted, 4);
});

const hosted = (body, n) => `xor %edi,%edi; mov $${n},%ecx
header: ${body}
dec %ecx; jnz header
mov %edi,%eax; mov %ecx,%ebx
${report16}`;

async function inImage(image, f) {
  const streams = [[], []];
  const result = await run(image, (fd, bytes) => {
    streams[fd - 1].push(Buffer.from(bytes));
    return bytes.length;
  }, options);
  assert.equal(result, f.native.status);
  assert.deepEqual(Buffer.concat(streams[0]), f.native.stdout);
  assert.deepEqual(Buffer.concat(streams[1]), f.native.stderr);
}

test('a direct countdown selects only the local loop, not its prologue or report', async () => {
  const guest = (await readFile(new URL('./guest.s', import.meta.url), 'utf8')).split('_start:')[1];
  const tiny = await assemble(guest);
  const reused = translate(tiny.bytes);
  await inImage(reused, tiny);
  assert.equal(reused.work.units, 0);
  await inImage(reused, tiny);
  assert.equal(reused.work.units, 0);
  await inImage(reused, tiny);
  assert.equal(reused.work.compiled, 0);
  assert.equal(reused.work.links, 0);
  const long = guest.replace('$1000,', '$100000,').replace('$3000,', '$300000,');
  for (const [body, emitted] of [[long, 3], [hosted(forward, 10000), 6],
    [hosted(overlap, 10000), 8]]) {
    const f = await assemble(body);
    assert.equal(f.native.status, 37);
    const image = translate(f.bytes);
    for (const field of ['initialDecoded', 'initialEmitted', 'initialGeneratedUnits']) {
      assert.equal(image.admission[field], 0);
    }
    await inImage(image, f);
    const first = {...image.work};
    assert.equal(first.units, 1);
    assert.equal(first.compiled, 1);
    assert.equal(first.emitted, emitted);
    await Promise.all([inImage(image, f), inImage(image, f)]);
    for (const field of ['decoded', 'units', 'emitted', 'compiled']) {
      assert.equal(image.work[field], first[field], field);
    }
    assert.equal(image.work.links, 3);
    await inImage(image.bytes, f);
    await inImage(await image.module(), f);
  }
});

test('an observed direct loop resumes the same exact PC across finite grants', async () => {
  for (const body of [forward, overlap, 'test $1,%ecx; jz even; inc %edi; jmp tail; even:add $2,%edi; tail:']) {
    const f = await assemble(hosted(body, 100000));
    const root = await translate(f.bytes).module();
    const fromImage = () => {
      const owner = instantiate(root, silent);
      owner.start(options);
      return owner;
    };
    // The direct launch can run an acyclic lap after an interior entry;
    // a normal Image uses its ordinary generated dispatch.
    for (const boot of [fromImage, () => bootDirect(module, f.bytes, silent)]) {
      const generated = boot(), reference = boot();
      await compareCuts(generated, reference, f.symbols.get('header'));
    }
  }
});

async function compareCuts(generated, reference, entry) {
  const before = generated.context();
  assert.equal(generated.run(0, true).code, 0);
  assert.deepEqual(generated.context(), before);
  // Only after both real arms have retired are all starts known.
  // Landing on the header gives no credit toward the next lap.
  let returns = 0;
  do {
    assert.equal(generated.run(1, true).code, 0);
    assert.equal(reference.run(1).code, 0);
    assert.deepEqual(generated.context(), reference.context());
    if (generated.context().pc === entry && generated.work().retired > 2n) returns++;
    assert.ok(generated.work().retired <= 64n);
  } while (returns !== 2);
  assert.equal(generated.work().regionBuilds, 0n);
  const retired = generated.work().retired;
  assert.equal(generated.run(0, true).code, 0);
  assert.equal(generated.run(1, true).code, 6);
  assert.equal(generated.work().retired, retired);
  assert.ok(WebAssembly.validate(generated.pendingModule()));
  assert.equal(await generated.compilePending(), true);
  const work = generated.work(), slot = generated.entry(entry);
  let calls = 0n;
  for (const grant of [0, ...Array(28).fill(1), 8191, 0, 8192, 8193]) {
    assert.equal(generated.run(grant, true).code, 0);
    const target = generated.work().retired;
    assert.equal(target, reference.work().retired + BigInt(grant));
    while (reference.work().retired < target) {
      const at = reference.work().retired;
      const stop = reference.run(Number(target - at));
      assert.ok(stop.code === 0 || stop.code === 6);
      assert.ok(reference.work().retired > at);
    }
    assert.deepEqual(generated.context(), reference.context());
    assert.deepEqual(generated.entry(entry), slot);
    if (grant) calls++;
    assert.equal(generated.work().compiledEntries, calls);
    assert.equal(generated.work().compiledRetired, target - retired);
    for (const key of ['decoded', 'fetched', 'regionBuilds', 'emittedInstructions']) {
      assert.equal(generated.work()[key], work[key], key);
    }
  }
}

test('a one-shot overlap does not cause speculative compilation on any owner', async () => {
  const f = await assemble(`xor %eax,%eax; jz inside
whole: .byte 0xb8
inside: .byte 0xb8,37,0,0,0
mov %eax,%edi; mov $60,%eax; syscall`);
  assert.equal(f.native.status, 37);
  assert.equal(f.symbols.get('inside'), f.symbols.get('whole') + 1n);
  const image = translate(f.bytes);
  for (let i = 0; i < 3; ++i) await inImage(image, f);
  assert.equal(image.work.units, 0);
  assert.equal(image.work.compiled, 0);
  assert.equal(image.work.links, 0);
});

test('initial demand counts future taken edges, not the last exit', async () => {
  // 16 instructions per lap. 257 laps have only 255 more returns
  // after the observed one, so there is no cold build at the boundary.
  for (const [laps, builds] of [[32, [0, 0]], [257, [0, 0]], [258, [1, 1]]]) {
    const f = await assemble(hosted('inc %edi;'.repeat(14), laps));
    assert.equal(f.native.status, 37);
    const image = translate(f.bytes);
    for (const count of builds) {
      await inImage(image, f);
      assert.equal(image.work.units, count);
      assert.equal(image.work.compiled, count);
    }
  }
});

test('a large initial counter does not authorize an early exit or a counter rewrite', async () => {
  for (const body of [
    'dec %eax; jz finish',
    'dec %eax; jnz keep; mov $1,%ecx; keep:',
    'dec %eax; jnz keep; mov $1,%cx; keep:',
  ]) {
    const f = await assemble('mov $2,%eax; mov $40000,%ecx; header: ' + body
      + '; dec %ecx; jnz header; finish: mov %ecx,%ebx; ' + report16);
    assert.equal(f.native.status, 37);
    const image = translate(f.bytes);
    for (let i = 0; i < 3; ++i) await inImage(image, f);
    assert.equal(image.work.requests, 0);
  }
});

test('the long arm of the first lap is not a lower bound on later work', async () => {
  const f = await assemble('xor %eax,%eax; mov $300,%ecx; header: cmp $300,%ecx; jne skip; '
    + 'inc %eax;'.repeat(30) + 'skip: dec %ecx; jnz header; mov %ecx,%ebx; ' + report16);
  assert.equal(f.native.status, 37);
  assert.equal(f.native.stdout.readBigUInt64LE(), 30n);
  const image = translate(f.bytes);
  await inImage(image, f);
  assert.equal(image.work.requests, 0);
});
