import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {createElfRunner} from '../../src/index.mjs';
import {assemble} from './support.mjs';

const wasm = await readFile(process.env.SODS_WASM);
const prepare = (indirect, start, laps) => `
mov $-3,%rax
mov $0x5555,%edx
lea data+${start}(%rip),%rsi
mov $${laps},%ecx
${indirect ? 'lea loop(%rip),%r15; jmp *%r15' : ''}
loop:
mov (%rsi),%rdx
add %rdx,%rax
add $8,%rsi
dec %ecx
jnz loop
pushfq
push %rcx
push %rsi
push %rdx
push %rax
mov %rsp,%rsi
mov $40,%edx
mov $1,%edi
mov $1,%eax
syscall
mov $37,%edi
mov $60,%eax
syscall
.section .data
.balign 4096
data:
.fill 512,8,0x17
`;
async function check(indirect, start, laps, smallGrants, secondPage) {
  const code = prepare(indirect, start, laps)
    + (secondPage ? '.fill 512,8,0x35\n' : '');
  const fixture = await assemble(code, false, secondPage);
  const launch = await createElfRunner(wasm);
  let owner;
  const captures = [];
  const modules = [];
  const Instance = WebAssembly.Instance;
  const compile = WebAssembly.compile;
  WebAssembly.Instance = function (...args) {
    const instance = new Instance(...args);
    const e = instance.exports;
    if (!e.sods_run_snapshot) return instance;
    owner = e;
    if (!smallGrants) return instance;
    let cursor = 0;
    return {exports: {...e, sods_run_snapshot(grant, ...args) {
      const cuts = [1, 4, 2, 11, 3, 17, 6, 41, 9, 67];
      return e.sods_run_snapshot(Math.min(grant, cuts[cursor++ % cuts.length]), ...args);
    }}};
  };
  WebAssembly.compile = async function (...args) {
    const module = await Reflect.apply(compile, this, args);
    modules.push(module);
    return module;
  };
  try {
    const run = () => launch(fixture.bytes, (fd, bytes) => {
      captures.push([fd, Buffer.from(bytes)]);
      return bytes.length;
    }, {randomBytes: new Uint8Array(16)});
    if (secondPage) {
      assert.equal(await run(), 37);
      assert.equal(fixture.native.status, 37);
      assert.deepEqual(captures, [[1, fixture.native.stdout]]);
    } else {
      await assert.rejects(run(), /guest execution stopped \(2\)/);
      assert.equal(owner.sods_pc(), fixture.symbols.get('loop'));
      assert.equal(owner.sods_register(0), BigInt.asIntN(64, -3n));
      assert.equal(owner.sods_register(2), 0x5555n);
      assert.equal(owner.sods_register(1), BigInt(laps));
      assert.deepEqual(captures, []);
    }
    assert(modules.some(m => {
      const imports = WebAssembly.Module.imports(m);
      const names = WebAssembly.Module.exports(m).map(x => x.name);
      return imports.length === 1 && imports[0].name === 'stack'
        && names.includes('run') && names.includes('resume');
    }), 'the real SDK must install the word fold with resumable cuts');
  } finally {
    WebAssembly.Instance = Instance;
    WebAssembly.compile = compile;
  }
}

test('direct and indirect entries preserve unaligned words and flags at exact grants', async () => {
  await check(false, 3, 810, false, true);
  await check(true, 4093, 21, true, true);
});

test('a split word faults at the load without changing any loaded register', async () => {
  await check(true, 4093, 2, false, false);
});
