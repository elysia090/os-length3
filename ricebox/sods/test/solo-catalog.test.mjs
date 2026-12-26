import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {open, run} from '../src/index.mjs';
import {assemble} from './runtime/support.mjs';

const compiler = await readFile(process.env.SODS_WASM);
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};

test('a fresh Image validates its directory before exposing guest output', async () => {
  const guest = await assemble(`
    mov $1,%eax; mov $1,%edi; lea marker(%rip),%rsi; mov $1,%edx; syscall
    mov $60,%eax; mov $37,%edi; syscall
    .section .rodata
    marker: .ascii "A"`);
  assert.equal(guest.native.status, 37);
  assert.equal(guest.native.stdout.toString(), 'A');
  const module = new WebAssembly.Module(compiler);
  const image = (await open(module))(guest.bytes);
  await image.module();
  const sentinel = new Error('directory unavailable');
  const sections = WebAssembly.Module.customSections;
  const writes = [];
  try {
    WebAssembly.Module.customSections = function (m, name) {
      if (m === module && name === 'sods.directory') throw sentinel;
      return sections.call(this, m, name);
    };
    await assert.rejects(run(image, (fd, bytes) => {
      writes.push([fd, ...bytes]);
      return bytes.length;
    }, options), error => error === sentinel);
    assert.deepEqual(writes, []);
  } finally {
    WebAssembly.Module.customSections = sections;
  }
});

test('a first reader resumes intake after a peer publishes and retires', async () => {
  const guest = await assemble(`
    cmpq $2,(%rsp)
    je skip
    mov $5000,%ebx
  own:
    lea first(%rip),%r11
    call *%r11
    dec %ebx
    jnz own
  skip:
    mov $5000,%ebx
  both:
    lea shared(%rip),%r11
    call *%r11
    dec %ebx
    jnz both
    mov $60,%eax
    syscall
  first:
    mov $17,%r10d
    ret
    .balign 256
  shared:
    mov $37,%edi
    xor %r10d,%r10d
    ret`);
  assert.equal(guest.native.status, 37);
  const image = (await open(compiler))(guest.bytes);
  await image.module();
  const silent = () => assert.fail('unexpected output');
  const blocked = Promise.withResolvers(), release = Promise.withResolvers();
  const compile = WebAssembly.compile;
  let jobs = 0;
  try {
    WebAssembly.compile = function (...args) {
      const task = Reflect.apply(compile, WebAssembly, args);
      if (++jobs !== 1) return task;
      blocked.resolve();
      return release.promise.then(() => task);
    };
    const first = run(image, silent, options);
    await Promise.race([blocked.promise, first.then(() => assert.fail('no first preparation'))]);
    assert.equal(await run(image, silent, {...options, argv: ['guest', 'peer']}), 37);
    release.resolve();
    assert.equal(await first, 37);
    // Identical native code can be interned even when it was generated
    // twice. A third build here means the peer's preparation was missed.
    const {requests, links, units, compiled} = image.work;
    assert.deepEqual({requests, links, units, compiled, jobs},
      {requests: 3, links: 3, units: 2, compiled: 2, jobs: 2});
  } finally {
    release.resolve();
    WebAssembly.compile = compile;
  }
});

test('a failed first section read precedes any output from a pristine Image', async () => {
  const guest = await assemble(`
    mov $1,%eax; mov $1,%edi; lea marker(%rip),%rsi; mov $1,%edx; syscall
    mov $60,%eax; mov $37,%edi; syscall
    .section .rodata
    marker: .ascii "A"`);
  assert.equal(guest.native.status, 37);
  const image = (await open(compiler))(guest.bytes);
  await image.module();
  const Instance = WebAssembly.Instance;
  const sentinel = new Error('section unavailable');
  const writes = [];
  try {
    WebAssembly.Instance = function (module, imports) {
      const instance = new Instance(module, imports);
      if (!instance.exports.envelope) return instance;
      return {exports: {...instance.exports, envelope() { throw sentinel; }}};
    };
    await assert.rejects(run(image, (fd, bytes) => {
      writes.push([fd, ...bytes]);
      return bytes.length;
    }, options), error => error === sentinel);
    assert.deepEqual(writes, []);
  } finally {
    WebAssembly.Instance = Instance;
  }
});
