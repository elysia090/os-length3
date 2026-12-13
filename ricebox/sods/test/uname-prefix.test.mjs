import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import test from 'node:test';
import {assemble, guest, halt, translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

const size = 390;
const boundary = 0x409000;
function fixture(available, permission) {
  const script = `ENTRY(_start)
PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(${permission}); }
SECTIONS { . = 0x402000; .text : { *(.text) } :x
           . = 0x408000; .a : { *(.a) } :a .b : { *(.b) } :b }`;
  return assemble(guest(`
    mov $${boundary - available},%edi; mov $63,%eax; syscall
    mov %rax,result(%rip)
    mov $1,%eax; mov $1,%edi; lea result(%rip),%rsi; mov $8,%edx; syscall
    mov $1,%eax; mov $1,%edi; mov $${boundary - available - 1},%esi; mov $392,%edx; syscall
    mov $37,%edi; ${halt}`, `
    .section .a,"aw"
    result: .fill 4096,1,0xa5
    .section .b,"aw"
    .fill 4096,1,0xa5`), script);
}

async function read(f) {
  const host = spawnSync(f.file, [], {timeout: 1500});
  assert.ifError(host.error);
  assert.equal(host.status, 37);
  const result = [];
  const status = await run(translate(f.elf), (fd, chunk) => {
    assert.equal(fd, 1);
    result.push(Buffer.from(chunk));
    return chunk.length;
  });
  assert.equal(status, 37);
  return [host.stdout, Buffer.concat(result)];
}

test('uname copies the first writable bytes before EFAULT, without touching either guard', async () => {
  // Compare each machine with its own complete identity. Host names and
  // release strings are not part of the guest ABI or test diagnostics.
  const reference = await read(fixture(size, 4));
  for (const [space, permission] of [[0, 4], [1, 4], [65, 4], [389, 4], [390, 4], [1, 6]]) {
    const full = space === size || permission === 6;
    const n = full ? size : space;
    const both = await read(fixture(space, permission));
    for (const [i, bytes] of both.entries()) {
      assert.equal(bytes.length, size + 10);
      assert.equal(bytes.readBigInt64LE(), full ? 0n : -14n);
      assert.equal(bytes[8], 0xa5);
      assert.ok(bytes.subarray(9, 9 + n).equals(reference[i].subarray(9, 9 + n)),
        'writable prefix ' + n);
      assert.ok(bytes.subarray(9 + n).equals(Buffer.alloc(size + 1 - n, 0xa5)));
    }
  }
});
