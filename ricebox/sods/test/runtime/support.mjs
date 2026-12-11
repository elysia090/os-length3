// Independent Linux assembler/linker programs are the oracle. This helper
// knows transport and bytes, never x86 execution semantics.
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

import {instantiate, open} from '../../src/engine.mjs';

export {instantiate};

export const module = await open(await readFile(process.env.SODS_WASM));
export async function assemble(code, pie = false, executeNative = true, stdin) {
  const dir = await mkdtemp(join(tmpdir(), 'sods-native-'));
  try {
    await writeFile(join(dir, 'test.s'), `.global _start
.text
_start:
${code}
`);
    execFileSync('as', ['--64', '-o', join(dir, 'test.o'), join(dir, 'test.s')]);
    execFileSync('ld', [
      ...(pie ? ['-pie', '--no-dynamic-linker'] : []), '-o', join(dir, 'test'),
      join(dir, 'test.o')
    ]);
    const bytes = await readFile(join(dir, 'test'));
    const native = executeNative ? spawnSync(join(dir, 'test'), [], {timeout: 3000, input: stdin}) : null;
    const symbols = new Map(execFileSync('nm', ['-n', join(dir, 'test')], {encoding: 'utf8'})
                                .trim()
                                .split('\n')
                                .map(line => {
                                  const [address, , name] = line.trim().split(/\s+/);
                                  return [name, BigInt('0x' + address)];
                                }));
    return {bytes, native, symbols};
  } finally {
    await rm(dir, {recursive: true, force: true});
  }
}
export async function equivalent(code, budgets = [8192]) {
  const input = await assemble(code);
  assert.equal(input.native.signal, null);
  assert.equal(input.native.status, 37);
  for (const budget of budgets) {
    const chunks = [];
    const r = instantiate(module, (_, b) => {
      chunks.push(Buffer.from(b));
      return b.length
    });
    r.load(input.bytes);
    let stop;
    for (let n = 0; n < 100000; n++) {
      stop = r.run(budget);
      if (stop.code === 6) {
        await r.compilePending();
        continue;
      }
      if (stop.code !== 0) break;
    }
    assert.equal(stop.code, 1);
    assert.equal(stop.exit, 37);
    assert.deepEqual(Buffer.concat(chunks), input.native.stdout);
  }
}
export const report16 = `sub $16,%rsp
mov %rax,(%rsp)
mov %rbx,8(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
