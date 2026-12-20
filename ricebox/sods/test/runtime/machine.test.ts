import assert from 'node:assert/strict';
import {test} from 'node:test';
import {startMachine} from '../../src/sdk/index.ts';
import {instantiate, STOP} from '../../src/sdk/engine.ts';
import {assemble, module} from './support.ts';
import {assemble as link} from './native-oracle.ts';

// A minimal boot protocol header with a protected payload. No distribution,
// firmware, QEMU, assembler or network is needed to check the board handoff.
const entry = 1 << 20;
const ramBytes = 4 << 20;
function kernel(code: number[]) {
  const image = Buffer.alloc(6 * 512);
  image.writeUInt32LE(32, 0x1f4);
  image.writeUInt16LE(0xaa55, 0x1fe);
  image[0x201] = 0x66;
  image.write('HdrS', 0x202);
  image.writeUInt16LE(0x20c, 0x206);
  image[0x211] = 1;
  image.writeUInt32LE(ramBytes - 1, 0x22c);
  image.writeUInt32LE(4096, 0x230);
  image[0x234] = image[0x236] = 1;
  image.writeUInt32LE(32, 0x238);
  image.writeUInt32LE(entry, 0x258);
  image.writeUInt32LE(entry, 0x260);
  image.set(code, 5 * 512);
  return image;
}

test('machine handoff snapshots inputs and a split grant preserves state and precise halt', async () => {
  const code = [0x40, 0x50, 0x5b, 0x0f, 0x18, 0x0d, 0xff, 0xff, 0xff, 0xff, 0xf4, 0x40];
  const image = kernel(code), initrd = Uint8Array.of(9,8,7);
  const first = startMachine(module, {image, initrd, commandLine: 'one', ramBytes});
  image.fill(0);
  initrd.fill(0);
  const a = await first;
  const b = await startMachine(module, {image: kernel(code), initrd: Uint8Array.of(9,8,7), commandLine: 'one', ramBytes});
  try {
    assert.equal(a.physical8(BigInt(ramBytes - 4096)), 9);
    assert.equal(a.physical8(0x20000n), 111);
    assert.equal(a.mode(), 32);
    const before = a.work();
    const inspect = a.instructionBytes();
    assert.deepEqual([...inspect.slice(0, code.length)], code);
    inspect.fill(0);
    assert.equal(a.instructionBytes()[0], code[0]);
    assert.deepEqual(a.work(), before);
    assert.equal(a.run(0).code, STOP.budget);
    assert.equal(a.work().units, 0n);
    assert.equal(a.run(2).code, STOP.budget);
    assert.equal(a.context().gpr[4], 0x3fffcn);
    assert.equal(a.run(8).code, STOP.halt);
    assert.equal(a.run(1).code, STOP.halt);
    assert.equal(b.run(10).code, STOP.halt);
    assert.deepEqual(a.context(), b.context());
    assert.deepEqual([a.work().units, a.work().retired, a.context().gpr[3]], [5n,5n,1n]);
    assert.throws(() => a.physical8(BigInt(ramBytes)), RangeError);
    assert.throws(() => a.run(-1), RangeError);
  } finally { a.discard(); b.discard(); }
});

test('COM1 distinguishes divisor, data, empty, and full buffers without process calls', async () => {
  const image = kernel([
    0xba,0xfb,3,0,0, 0xb0,0x80, 0xee,  // LCR.DLAB
    0xba,0xf8,3,0,0, 0xb0,1, 0xee,     // divisor low, no output
    0xba,0xfb,3,0,0, 0xb0,3, 0xee,     // 8N1
    0xba,0xf8,3,0,0, 0xec, 0xee, 0xf4, // echo exactly one received byte
  ]);
  const cpu = await startMachine(module, {image, ramBytes});
  try {
    assert.throws(() => cpu.receive(256), RangeError);
    assert(cpu.receive(0x5a));
    assert(!cpu.receive(0x5b));
    assert.equal(cpu.run(11).code, STOP.budget);
    assert.equal(cpu.transmit(), undefined);
    assert.equal(cpu.run(2).code, STOP.halt);
    assert.equal(cpu.transmit(), 0x5a);
    assert.equal(cpu.transmit(), undefined);
    assert(cpu.receive(0));
  } finally { cpu.discard(); }
});

test('the loader refuses partial, overlapping and ill-formed layouts before dispatch', async () => {
  const image = kernel([0xf4]);
  for (const options of [
    {image: image.subarray(0, 511)}, {image: image.subarray(0, -1)},
    {image, ramBytes: ramBytes - 1}, {image, initrd: new Uint8Array(2 * entry + 1)},
    {image, commandLine: 'x\0y'}, {image, commandLine: 'z'.repeat(33)},
  ]) await assert.rejects(startMachine(module, {ramBytes, ...options}), RangeError);
});

test('neither a local nor a delegated ELF can execute privileged board operations', async () => {
  const {bytes} = await assemble('cli\nhlt', false, false);
  for (const delegated of [false, true]) {
    const cpu = await instantiate(module, () => assert.fail('unexpected write'));
    try {
      cpu.load(bytes);
      if (delegated) cpu.externalCalls();
      const pc = cpu.context().pc;
      assert.equal(cpu.run(1).code, 3);
      assert.equal(cpu.context().pc, pc);
      assert.equal(cpu.work().retired, 0n);
    } finally { cpu.discard(); }
  }
});

function longMode(body: string) {
  const {elf: payload} = link(`.text
    .code32
    movl $0x2007,0x1000
    movl $0x3007,0x2000
    movl $0x83,0x3000
    movl $0x200087,0x3008
    lgdt gdtr
    mov $0x20,%eax
    mov %eax,%cr4
    mov $0x1000,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    mov $0x101,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80010011,%eax
    mov %eax,%cr0
    pushl $16
    pushl $kernel64
    lret
  .code64
  kernel64:
    ${body}
  gdt:
    .quad 0, 0, 0x00af9b000000ffff, 0x00cf93000000ffff, 0
    .quad 0x00cff3000000ffff, 0x00affb000000ffff, 0x0000890500000067, 0
  gdtr: .short gdtr-gdt-1
    .long gdt
  idtr: .short 4095
    .quad 0x6000
  `, `OUTPUT_FORMAT(binary)
  SECTIONS { . = ${entry}; .text : { *(.text) } }`);
  return kernel([...payload]);
}

test('the public boot entry reaches a user syscall and delivers a protected OUT to the guest IDT', async () => {
  // Keep the low 2 MiB supervisor-only. Build every descriptor, mapping
  // and return frame with guest instructions before executing user code.
  const image = longMode(`
    mov $0xc0000081,%ecx
    mov $0x00230010,%edx
    xor %eax,%eax
    wrmsr
    inc %ecx
    xor %edx,%edx
    mov $service,%eax
    wrmsr
    movq $0x60000,0x50004
    mov $0x38,%eax
    ltr %ax
    mov $fault,%eax
    mov %ax,0x60d0
    movw $16,0x60d2
    movw $0x8e00,0x60d4
    shr $16,%eax
    mov %ax,0x60d6
    lidt idtr(%rip)
    mov $user,%esi
    mov $0x200000,%edi
    mov $(end_user-user),%ecx
    rep movsb
    pushq $0x2b
    pushq $0x300000
    pushq $2
    pushq $0x33
    pushq $0x200000
    iretq
  user:
    mov $0x40,%eax
    syscall
    inc %eax
    outb %al,%dx
    ud2
  end_user:
  service:
    mov $0x3f8,%edx
    outb %al,%dx
    sysretq
  fault:
    outb %al,%dx
    hlt
  `);
  async function run(grant: number) {
    const cpu = await startMachine(module, {image, ramBytes});
    try {
      while (cpu.work().units < 512n) {
        const stop = cpu.run(grant);
        if (stop.code === STOP.compile) await cpu.compilePending();
        else if (stop.code !== STOP.budget) {
          assert.equal(stop.code, STOP.halt, `stop at 0x${stop.pc.toString(16)}`);
          break;
        }
      }
      assert(cpu.work().units < 512n);
      assert.equal(cpu.mode(), 64);
      assert.deepEqual([cpu.transmit(), cpu.transmit(), cpu.transmit()], [0x40, 0x41, undefined]);
      const sp = cpu.context().gpr[4]!;
      assert.equal(sp, 0x60000n - 48n);
      const frame = Buffer.from(Array.from({length: 48}, (_, i) => cpu.physical8(sp + BigInt(i))));
      assert.equal(frame.readBigUInt64LE(0), 0n);       // #GP(0)
      assert.equal(frame.readBigUInt64LE(8), 0x200009n); // faulting OUT
      assert.equal(frame.readBigUInt64LE(16), 0x33n);  // user CS
      assert.equal(frame.readBigUInt64LE(32), 0x300000n);
      assert.equal(frame.readBigUInt64LE(40), 0x2bn);
      return [cpu.context(), cpu.work().units, cpu.work().retired];
    } finally { cpu.discard(); }
  }
  assert.deepEqual(await run(1), await run(512));
});

// Use the same board under single-instruction and full grants. The warm
// loop must enter generated code. Every inspected byte is physical RAM.
async function runWords(body: string, addresses: number[], cut?: number) {
  const image = longMode(`
    mov $0x90000,%esp
    mov $16000,%ecx
    ${body}
    hlt
  `);
  async function run(grant: number, bind = grant > 1) {
    const cpu = await startMachine(module, {image, ramBytes});
    try {
      for (;;) {
        const stop = cpu.run(grant);
        if (stop.code === STOP.compile) {
          // A long unbound grant exercises the same scalar code between cuts.
          if (bind) assert(await cpu.compilePending());
        } else if (stop.code !== STOP.budget) {
          assert.equal(stop.code, STOP.halt, `stop at 0x${stop.pc.toString(16)}`);
          break;
        }
        assert(cpu.work().units < 1000000n);
      }
      const work = cpu.work();
      if (bind) assert(work.tier1Retired > 10000n);
      else assert.equal(work.tier1Retired, 0n);
      const words = addresses.map(a => Buffer.from(Array.from({length:8}, (_, i) =>
        cpu.physical8(BigInt(a + i)))).readBigUInt64LE());
      return {context: cpu.context(), units: work.units, retired: work.retired, words};
    } finally { cpu.discard(); }
  }
  const result = await run(1000000);
  assert.deepEqual(result, await run(1));
  assert.deepEqual(result, await run(257, false));
  if (cut) assert.deepEqual(result, await run(cut));
  return result;
}

test('paged words preserve width, stack values, lazy backing and split accesses', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movabs $0x1122334455667788,%rax
    xor %ebx,%ebx
  again:
    mov %al,1(%rdi)
    mov %ax,2(%rdi)
    mov %eax,4(%rdi)
    mov 1(%rdi),%bl
    mov 2(%rdi),%bx
    mov 4(%rdi),%edx
    mov %rax,4093(%rdi)
    push %rax
    mov 4093(%rdi),%r9
    pop %r8
    pushfq
    pop %r10
    dec %ecx
    jnz again
  `, [0x70000,0x70ffd]);
  assert.deepEqual(result.words,[0x5566778877888800n,0x1122334455667788n]);
  const r = result.context.gpr;
  assert.deepEqual([r[3],r[2],r[8],r[9]],[0x7788n,0x55667788n,result.words[1],result.words[1]]);
});

test('an observed page-table store revokes both word translations before the next use', async () => {
  const result = await runWords(`
    movl $11,0x70000
    movl $31,0x270000
    mov $0x270000,%edi
    mov $0x87,%edx
    xor %ebx,%ebx
  remap:
    mov %rdx,0x3008
    mov (%rdi),%eax
    mov %rax,8(%rdi)
    add %rax,%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz remap
  `,[0x70008,0x270008,0x3008]);
  assert.equal(result.context.gpr[3],8000n * 42n);
  assert.deepEqual(result.words,[11n,31n,0x2000e7n]); // the final walk set accessed and dirty
});

test('a store to an observed instruction cuts before the next operation', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    lea update+1(%rip),%rsi
  repeat:
    cmp $1,%ecx
    cmove %rsi,%rdi
    movb $42,(%rdi)
  update:
    mov $7,%ebx
    dec %ecx
    jnz repeat
  `,[0x70000]);
  assert.equal(result.context.gpr[3],42n);
});

const pageFaultGate = `
    mov $fault,%eax
    mov %ax,0x60e0
    movw $16,0x60e2
    movw $0x8e00,0x60e4
    shr $16,%eax
    mov %ax,0x60e6
    lidt idtr(%rip)
`;

test('a split store into a read-only page faults without writing the first fragment', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    movq $0x200085,0x3008
    mov 0x200000,%r10
    mov $0x70000,%edi
    mov $0x1ffffd,%esi
    mov $-1,%rax
    lea store(%rip),%r12
    xor %ebx,%ebx
  write:
    cmp $1,%ecx
    cmove %rsi,%rdi
    mov %rax,%r11
    lea 1(%r11),%r10
  store:
    mov %rax,(%rdi)
    dec %ecx
    jnz write
    hlt
  fault:
    mov (%rsp),%rbx
    mov 8(%rsp),%r13
  `,[0x1ffffd,0x70000]);
  assert.equal(result.context.gpr[13], result.context.gpr[12]); // saved RIP is the failing store
  assert.equal(result.context.gpr[3], 3n); // supervisor write to a present page
  assert.deepEqual(result.words, [0n,0xffffffffffffffffn]);
});

test('a failed read inside a diamond leaves the result and the paid prefix intact', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    mov $0x70000,%edi
    movq $17,(%rdi)
    mov $0x3ffffc,%esi
    xor %ebx,%ebx
  next:
    cmp $1,%ecx
    cmove %rsi,%rdi
    mov (%rdi),%rax
    test $1,%ecx
    jz even
    inc %ebx
    jmp join
  even:
    add $2,%ebx
  join:
    dec %ecx
    jnz next
    hlt
  fault:
    mov %cr2,%r12
  `,[0x70000]);
  const r = result.context.gpr;
  assert.deepEqual([r[0],r[1],r[3],r[12]], [17n,1n,23999n,0x400000n]);
});

test('nested calls and ret imm commit the actual stack destination at a changed return', async () => {
  const result = await runWords(`
    lea outer(%rip),%rdi
    xor %ebx,%ebx
  again:
    sub $8,%rsp
    call *%rdi
    dec %ecx
    jnz again
    hlt
  outer:
    call inner
    ret $8
  inner:
    inc %ebx
    mov 8(%rsp),%rax
    lea changed(%rip),%rdx
    cmp $1,%ecx
    cmove %rdx,%rax
    mov %rax,8(%rsp)
    ret
  changed:
    mov $42,%esi
  `, [0x8fff0], 7);
  const r = result.context.gpr;
  assert.deepEqual([r[3], r[4], r[6], result.words[0]], [16000n, 0x90000n, 42n, r[2]]);
});

test('a paged arithmetic update preserves incoming carry and partial destinations', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movq $0,(%rdi)
    movq $-1,8(%rdi)
    xor %ebx,%ebx
  again:
    stc
    incb 8(%rdi)
    adcq $1,(%rdi)
    notw 10(%rdi)
    subl $1,12(%rdi)
    adc $0,%ebx
    dec %ecx
    jnz again
  `, [0x70000,0x70008], 5);
  assert.deepEqual(result.words, [32000n,0xffffc17fffffff7fn]);
  assert.equal(result.context.gpr[3], 0n);
});

test('a read hit cannot authorize an arithmetic write to a read-only page', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    movq $0x200085,0x3008
    mov 0x200000,%r10
    mov $0x70000,%edi
    mov $0x200000,%esi
    xor %ebx,%ebx
  again:
    cmp $1,%ecx
    cmove %esi,%edi
    stc
    adcq $1,(%rdi)
    dec %ecx
    jnz again
    hlt
  fault:
    mov (%rsp),%rbx
    mov 24(%rsp),%rdx
  `, [0x70000,0x200000]);
  assert.deepEqual(result.words,[31998n,0n]);
  assert.equal(result.context.gpr[3],3n);
  assert.equal(result.context.gpr[2] & 1n,1n);
});

test('truncated signed products preserve flags and handle both exceptional divisors', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movq $-1,(%rdi)
    xor %ebx,%ebx
  again:
    movabs $0x8000000000000000,%rax
    imul (%rdi),%rax
    seto %dl
    adc $0,%ebx
    imul $0,%rax,%rax
    adc $0,%ebx
    mov $0x40000000,%eax
    imul $-2,%eax,%eax
    adc $0,%ebx
    imul $-1,%eax,%eax
    adc $0,%ebx
    mov $0x1234ffff,%eax
    imul %ax,%ax
    adc $0,%ebx
    movabs $0x7fffffffffffffff,%r8
    imul $3,%r8,%r8
    adc $0,%ebx
    mov $-5,%r9
    imul $-1,%r9,%r9
    adc $0,%ebx
    dec %ecx
    jnz again
  `, [], 13);
  const r = result.context.gpr;
  assert.deepEqual([r[3], r[2] & 255n, r[0], r[8], r[9]],
    [48000n, 1n, 0x12340001n, 0x7ffffffffffffffdn, 5n]);
});

test('a cached word store checks the second page-table entry it overlaps', async () => {
  // Map a third virtual range to either physical frame. The byte just
  // before its PDE belongs to an unused entry and carries no watch.
  const result = await runWords(`
    movl $11,0x70000
    movl $31,0x270000
    mov $0x670000,%edi
    mov $0x8700,%edx
    xor %ebx,%ebx
  again:
    mov %rdx,0x3017
    mov (%rdi),%eax
    add %rax,%rbx
    xor $0x20000000,%edx
    dec %ecx
    jnz again
  `, [0x3018], 7);
  assert.equal(result.context.gpr[3],8000n * 42n);
  assert.deepEqual(result.words,[0x2000a7n]);
});

test('bit strings and conditional byte stores share word addressing and preserve flags', async () => {
  const result = await runWords(`
    mov $0x70008,%edi
    mov $-1,%rsi
    mov $35,%edx
    xor %ebx,%ebx
  again:
    cmp $1,%ecx
    btsq %rsi,(%rdi)
    setnc 8(%rdi)
    sete 9(%rdi)
    btq $127,-8(%rdi)
    adc $0,%ebx
    btrw %si,(%edi)
    setc 10(%rdi)
    btsl %edx,(%rdi)
    btcq $35,(%rdi)
    setc 11(%rdi)
    btq %rsi,(%rdi)
    setc 12(%rdi)
    dec %ecx
    jnz again
  `, [0x70000,0x70008,0x70010], 5);
  assert.deepEqual(result.words,[0n,0n,0x01010101n]);
  assert.equal(result.context.gpr[3],16000n);
});

test('a signed bit index faults at the selected word before publishing carry', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    movq $0x200085,0x3008
    mov 0x200000,%r10
    mov $0x70008,%edi
    mov $0x200008,%esi
    mov $-64,%r8
  again:
    cmp $1,%ecx
    cmove %esi,%edi
    stc
    btcq %r8,(%rdi)
    dec %ecx
    jnz again
    hlt
  fault:
    mov (%rsp),%rbx
    mov 24(%rsp),%rdx
  `, [0x70000,0x200000], 7);
  assert.deepEqual(result.words,[1n,0n]);
  assert.equal(result.context.gpr[3],3n);
  assert.equal(result.context.gpr[2] & 1n,1n);
});

test('an unwatched word in a page table never authorizes another entry', async () => {
  const result = await runWords(`
    movl $11,0x70000
    movl $31,0x270000
    mov $0x270000,%edi
    mov $0x87,%edx
    xor %ebx,%ebx
  remap:
    mov %rdx,0x3ff8
    mov %rdx,0x3008
    mov (%rdi),%eax
    add %rax,%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz remap
  `, [0x3008,0x3ff8], 11);
  assert.equal(result.context.gpr[3],8000n*42n);
  assert.deepEqual(result.words,[0x2000a7n,0x200087n]);
});

test('page reuse checks high virtual bits and the full width of the next word', async () => {
  for (const [target, fault] of [[0x1003ffff8n,0x1003ffff8n],[0x3ffff9n,0x400000n]]) {
    const result = await runWords(`
      ${pageFaultGate}
      mov $0x3ffff8,%edi
      movabs $${target},%rsi
      movq $11,(%rdi)
      xor %ebx,%ebx
    again:
      mov 0x3ffff8,%rax
      cmp $1,%ecx
      cmove %rsi,%rdi
      mov $-1,%eax
      add $1,%eax
      mov (%rdi),%rdx
      add %rdx,%rbx
      dec %ecx
      jnz again
      hlt
    fault:
      mov %cr2,%r12
      mov 24(%rsp),%r13
    `,[0x3ffff8],13);
    assert.equal(result.context.gpr[12],fault);
    // The second ADD cannot supersede the first across a faulting read.
    assert.equal(result.context.gpr[13] & 0x8d5n,0x55n);
    assert.equal(result.context.gpr[3],15999n*11n);
    assert.deepEqual(result.words,[11n]);
  }
});
