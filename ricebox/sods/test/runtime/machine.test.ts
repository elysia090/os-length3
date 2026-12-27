import assert from 'node:assert/strict';
import {test} from 'node:test';
import {startMachine} from '../../src/sdk/index.ts';
import {instantiate, STOP} from '../../src/sdk/engine.ts';
import {assemble, module} from './support.ts';
import {entry, ramBytes, kernel, longMode} from './long-mode.ts';

function vmlinux() {
  const elf = Buffer.alloc(0x200);
  elf.set([0x7f, 69, 76, 70, 2, 1, 1]);
  elf.writeUInt16LE(2, 16);
  elf.writeUInt16LE(62, 18);
  elf.writeUInt32LE(1, 20);
  elf.writeBigUInt64LE(BigInt(entry), 24);
  elf.writeBigUInt64LE(64n, 32);
  elf.writeUInt16LE(64, 52);
  elf.writeUInt16LE(56, 54);
  elf.writeUInt16LE(1, 56);
  elf.writeUInt32LE(1, 64); // PT_LOAD
  elf.writeUInt32LE(5, 68);
  elf.writeBigUInt64LE(0x100n, 72);
  elf.writeBigUInt64LE(0xffffffff81000000n, 80);
  elf.writeBigUInt64LE(BigInt(entry), 88);
  elf.writeBigUInt64LE(9n, 96);
  elf.writeBigUInt64LE(8192n, 104);
  elf.writeBigUInt64LE(256n, 112);
  elf.set([0x48,0x8b,0x04,0x25,0,0,0x40,0,0xf4,0xff], 0x100); // mov 4MiB,%rax; hlt; outside p_filesz
  return elf;
}

test('ELF64 starts at the physical entry and reads E820 memory through the ordinary page walk', async () => {
  for (const type of ['reserved', 'pmem'] as const) {
    const image = vmlinux(), bytes = Buffer.alloc(4096);
    bytes.writeBigUInt64LE(0x0123456789abcdefn);
    bytes[4095] = 77;
    const boot = startMachine(module, {image, ramBytes, memoryImage: {bytes, type}, commandLine: 'nokaslr'});
    image.fill(0);
    bytes.fill(0);
    const cpu = await boot;
    try {
      const read = (at: number, n: number) => Buffer.from(Array.from({length: n}, (_, i) => cpu.physical8(BigInt(at+i))));
      assert.equal(cpu.mode!(), 64);
      assert.equal(cpu.context().pc, BigInt(entry));
      assert.equal(cpu.context().gpr[6], 0x9000n);
      assert.equal(read(0x9218, 8).readBigUInt64LE(), 0n);
      assert.equal(read(0x91e8, 1)[0], 4);
      const region = read(0x92d0 + 3*20, 20);
      assert.equal(region.readBigUInt64LE(), BigInt(ramBytes));
      assert.equal(region.readBigUInt64LE(8), 4096n);
      assert.equal(region.readUInt32LE(16), type === 'pmem' ? 12 : 2);
      assert.equal(read(entry+9, 1)[0], 0);
      assert.equal(read(entry+8191, 1)[0], 0);
      assert.equal(read(ramBytes+4095, 1)[0], 77);
      assert.throws(() => cpu.physical8(BigInt(ramBytes + 4096)), RangeError);
      assert.equal(cpu.run(0).code, STOP.budget);
      assert.equal(cpu.work().units, 0n);
      assert.equal(cpu.run(1).code, STOP.budget);
      assert.equal(cpu.context().gpr[0], 0x0123456789abcdefn);
      assert.equal(cpu.run(1).code, STOP.halt);
    } finally { cpu.discard(); }
  }
});

test('reject invalid ELF segments, entry, initrd and memory image before starting a CPU', async () => {
  for (const [offset, value] of [[16,3], [24,entry+9], [32,500], [64,3], [68,4], [72,511],
                                 [88,0x9000], [96,0], [104,8], [104,ramBytes], [112,7]]) {
    const image = vmlinux();
    image.writeUInt32LE(value, offset);
    await assert.rejects(startMachine(module, {image, ramBytes}), RangeError);
  }
  const overlap = vmlinux();
  overlap.writeUInt16LE(2, 56);
  overlap.copy(overlap, 120, 64, 120);
  await assert.rejects(startMachine(module, {image: overlap, ramBytes}), RangeError);
  const image = vmlinux();
  await assert.rejects(startMachine(module, {image, ramBytes, initrd: new Uint8Array(ramBytes-entry)}), RangeError);
  await assert.rejects(startMachine(module, {image, ramBytes, commandLine: 'a'.repeat(2048)}), RangeError);
  for (const size of [1,4095,4097]) {
    const memoryImage = {type: 'reserved' as const, bytes: new Uint8Array(size)};
    await assert.rejects(startMachine(module, {image, ramBytes, memoryImage}), RangeError);
  }
});

test('clock leaves report the PIT-derived TSC rate without advertising random or performance instructions', async () => {
  for (const leaf of [0, 1, 0xa, 0x15, 0x16]) {
    const cpu = await startMachine(module, {image: kernel([0xb8,leaf,0,0,0,0x0f,0xa2,0xf4]), ramBytes});
    try {
      assert.equal(cpu.run(4).code, STOP.halt);
      const [eax, ecx, edx, ebx] = cpu.context().gpr;
      if (leaf === 0) assert.equal(eax, 0x16n);
      if (leaf === 1) {
        assert.equal(ecx & (1n << 30n), 0n);
        assert.equal(edx & ((1n << 7n) | (1n << 12n)), 0n);
      }
      if (leaf === 0xa) assert.deepEqual([eax, ebx, ecx, edx], [0n,0n,0n,0n]);
      if (leaf === 0x15) assert.equal(ecx * ebx / eax, 1193182n * 256n);
      if (leaf === 0x16) assert.deepEqual([eax,ebx], [305n,305n]);
    } finally { cpu.discard(); }
  }
});

test('fast strings enabled without an enhanced byte-move hint', async () => {
  const image = kernel([0xb8,7,0,0,0, 0x0f,0xa2, 0xb9,0xa0,1,0,0, 0x0f,0x32, 0xf4]);
  const cpu = await startMachine(module, {image, ramBytes});
  try {
    assert.equal(cpu.run(2).code, STOP.budget);
    const [, , edx, ebx] = cpu.context().gpr;
    assert.equal(ebx & (1n << 9n), 0n);
    assert.equal(edx & (1n << 4n), 0n);
    assert.equal(cpu.run(4).code, STOP.halt);
    assert.equal(cpu.context().gpr[0], 1n);
  } finally { cpu.discard(); }
});

test('one optional Linux setup_data seed snapshots caller bytes before compilation', async () => {
  const image = vmlinux();
  const rngSeed = Uint8Array.from({length:32}, (_,i) => i+1);
  const launch = startMachine(module, {image, ramBytes, rngSeed});
  rngSeed.fill(0);
  const cpu = await launch;
  try {
    const read = (at: number, n: number) => Buffer.from(Array.from({length:n}, (_,i) => cpu.physical8(BigInt(at+i))));
    const addr = Number(read(0x9250,8).readBigUInt64LE());
    const data = read(addr,48);
    assert.equal(data.readBigUInt64LE(), 0n);
    assert.equal(data.readUInt32LE(8), 9);
    assert.equal(data.readUInt32LE(12), 32);
    assert.deepEqual([...data.subarray(16)], Array.from({length:32}, (_,i) => i+1));
    assert.equal(cpu.work().units, 0n);
  } finally { cpu.discard(); }
  await assert.rejects(startMachine(module, {image, ramBytes, rngSeed: new Uint8Array(31)}), RangeError);
});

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
    assert.equal(a.mode!(), 32);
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
      assert.equal(cpu.mode!(), 64);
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
async function runWords(body: string, addresses: number[], ...cuts: number[]) {
  return (await runWordsWork(body, addresses, ...cuts)).result;
}

// Also report the generated entries of the longest grant.
async function runWordsWork(body: string, addresses: number[], ...cuts: number[]) {
  let entries = 0n, resolutions = 0n;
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
      if (bind) assert(work.compiledRetired > 10000n);
      else assert.equal(work.compiledRetired, 0n);
      if (grant === 1000000) [entries, resolutions] = [work.compiledEntries, cpu.linkResolutions()];
      const words = addresses.map(a => Buffer.from(Array.from({length:8}, (_, i) =>
        cpu.physical8(BigInt(a + i)))).readBigUInt64LE());
      return {context: cpu.context(), units: work.units, retired: work.retired, words};
    } finally { cpu.discard(); }
  }
  const result = await run(1000000);
  assert.deepEqual(result, await run(1));
  assert.deepEqual(result, await run(257, false));
  for (const cut of cuts) assert.deepEqual(result, await run(cut));
  return {result, entries, resolutions};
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

test('locked exchanges update paged words in generated code like the owner', async () => {
  // Both CMPXCHG outcomes, every width, a high byte register, and the
  // flags of each form. The scalar run is the reference.
  const result = await runWords(`
    mov $0x70000,%edi
    movq $5,(%rdi)
    xor %r9,%r9
    xor %r10,%r10
  again:
    mov %ecx,%eax
    and $1,%eax
    lock xadd %rax,(%rdi)
    add %rax,%r9
    mov %ecx,%ebx
    xchg %ebx,8(%rdi)
    mov 8(%rdi),%edx
    lock xadd %dx,12(%rdi)
    mov %ecx,%eax
    lock cmpxchg %ecx,16(%rdi)
    pushfq
    pop %r11
    add %r11,%r10
    mov %ecx,%eax
    lock cmpxchg %ecx,20(%rdi)
    pushfq
    pop %r11
    add %r11,%r10
    mov $0x3700,%eax
    cmpxchg %ah,24(%rdi)
    lock xadd %bl,25(%rdi)
    mov %rcx,%rax
    xchg %rax,32(%rdi)
    add %rax,%r10
    dec %ecx
    jnz again
  `, [0x70000,0x70008,0x70010,0x70018,0x70020], 7, 101);
  // The counter sums 8000 odd values onto the initial five.
  assert.equal(result.words[0], 8005n);
  assert.equal(result.words[4], 1n);
});

test('indirect calls and jumps through memory and registers follow every target', async () => {
  // The table alternates its targets, so both the predicted arm and
  // the transfer to another target run in generated code.
  const result = await runWords(`
    mov $0x70000,%edi
    lea one(%rip),%rax
    mov %rax,(%rdi)
    lea two(%rip),%rax
    mov %rax,8(%rdi)
    lea back(%rip),%rax
    mov %rax,16(%rdi)
    lea next(%rip),%rax
    mov %rax,24(%rdi)
    xor %ebx,%ebx
  again:
    mov %ecx,%eax
    and $1,%eax
    call *(%rdi,%rax,8)
    lea skip(%rip),%r8
    jmp *%r8
  skip:
    jmp *16(%rdi,%rax,8)
  back:
    add $5,%rbx
  next:
    dec %ecx
    jnz again
    jmp done
  one:
    add $1,%rbx
    ret
  two:
    add $3,%rbx
    ret
  done:
  `, [0x70000]);
  // 8000 even laps take one and back, 8000 odd laps two and next.
  assert.equal(result.context.gpr[3], 8000n * 6n + 8000n * 3n);
});

test('a jump table with more than two targets stays inside one plan', async () => {
  // Four destinations in turn: none of them repeats on consecutive laps,
  // so only the table of observed targets keeps them in the plan. Each
  // rotates the sum first, so taking any wrong destination shows.
  const result = await runWords(`
    mov $0x70000,%edi
    lea t0(%rip),%rax
    mov %rax,(%rdi)
    lea t1(%rip),%rax
    mov %rax,8(%rdi)
    lea t2(%rip),%rax
    mov %rax,16(%rdi)
    lea t3(%rip),%rax
    mov %rax,24(%rdi)
    xor %ebx,%ebx
  again:
    mov %ecx,%eax
    and $3,%eax
    rol $5,%rbx
    jmp *(%rdi,%rax,8)
  t0:
    add $1,%rbx
    jmp next
  t1:
    add $10,%rbx
    jmp next
  t2:
    add $100,%rbx
    jmp next
  t3:
    add $1000,%rbx
  next:
    dec %ecx
    jnz again
  `, [0x70000]);
  let sum = 0n;
  const mask = (1n << 64n) - 1n;
  for (let n = 16000; n > 0; n--) {
    sum = ((sum << 5n) | (sum >> 59n)) & mask;
    sum = (sum + [1n, 10n, 100n, 1000n][n & 3]) & mask;
  }
  assert.equal(result.context.gpr[3], sum);
});

test('cli, sti, swapgs and rdtsc in generated code match the owner', async () => {
  // Every lap masks interrupts, reads through the other GS base and
  // sums the time stamp counter, which counts retired instructions.
  const result = await runWords(`
    mov $0xc0000101,%ecx
    mov $0x70000,%eax
    xor %edx,%edx
    wrmsr
    mov $0xc0000102,%ecx
    mov $0x70100,%eax
    wrmsr
    movq $3,0x70000
    movq $5,0x70100
    xor %ebx,%ebx
    xor %r9d,%r9d
    mov $16000,%r10d
  again:
    cli
    pushfq
    pop %rax
    add %rax,%r9
    swapgs
    add %gs:0,%rbx
    swapgs
    sti
    add %gs:0,%rbx
    rdtsc
    shl $32,%rdx
    or %rdx,%rax
    add %rax,%r9
    pushfq
    pop %rax
    add %rax,%r9
    dec %r10d
    jnz again
    mov $0xc0000102,%ecx
    rdmsr
    mov %eax,%r11d
  `, [0x70000]);
  assert.equal(result.context.gpr[3], 16000n * 8n);
  assert.equal(result.context.gpr[11], 0x70100n);
});

test('packed shifts and vector moves through pages match the owner', async () => {
  // Byte and lane shifts cover counts inside, at and beyond the lane,
  // and the vector moves cover aligned, unaligned and page-crossing words.
  const out = [0x70100, 0x70108, 0x70110, 0x70118, 0x70120, 0x70128, 0x70130, 0x70138,
    0x70140, 0x70148, 0x70ff8, 0x71000];
  const result = await runWords(`
    mov $0x70000,%edi
    movabs $0x0123456789abcdef,%rax
    mov %rax,(%rdi)
    movabs $0xfedcba9876543210,%rax
    mov %rax,8(%rdi)
    mov %rax,16(%rdi)
  again:
    movdqa (%rdi),%xmm0
    movdqu 3(%rdi),%xmm1
    movdqa %xmm0,%xmm2
    pslldq $5,%xmm2
    movdqa %xmm1,%xmm3
    psrldq $11,%xmm3
    por %xmm3,%xmm2
    movdqa %xmm2,0x100(%rdi)
    movdqa %xmm0,%xmm4
    psrldq $16,%xmm4
    pxor %xmm4,%xmm2
    movdqu %xmm2,0x111(%rdi)
    movdqa %xmm1,%xmm5
    psrlw $3,%xmm5
    psllq $17,%xmm5
    psrad $31,%xmm5
    movdqa %xmm5,0x120(%rdi)
    movdqa %xmm0,%xmm6
    psllq $64,%xmm6
    psrld $40,%xmm1
    por %xmm6,%xmm1
    movdqa %xmm1,0x130(%rdi)
    movdqu %xmm0,0xffc(%rdi)
    movdqu 0xffc(%rdi),%xmm7
    pmovmskb %xmm7,%eax
    add %rax,%rbx
    pmovmskb %xmm5,%eax
    add %rax,%rbx
    movq %xmm2,%rax
    add %rax,(%rdi)
    dec %ecx
    jnz again
  `, out, 7, 101);
  assert.notEqual(result.context.gpr[3], 0n);
});

test('cld and std in generated code reach pushf and a backward string copy', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movabs $0x0807060504030201,%rax
    mov %rax,(%rdi)
    xor %ebx,%ebx
  again:
    std
    pushf
    pop %rax
    shr $10,%eax
    and $1,%eax
    add %rax,%rbx
    lea 7(%rdi),%rsi
    mov %rdi,%r8
    lea 0x47(%rdi),%rdi
    mov $8,%r9d
    xchg %r9,%rcx
    rep movsb
    xchg %r9,%rcx
    mov %r8,%rdi
    cld
    pushf
    pop %rax
    shr $10,%eax
    add %rax,%rbx
    add 0x40(%rdi),%rbx
    dec %ecx
    jnz again
  `, [0x70040], 7, 101);
  assert.equal(result.words[0], 0x0807060504030201n);
  assert.equal(result.context.gpr[3], 16000n * (1n + 0x0807060504030201n) & 0xffffffffffffffffn);
});

test('REP moves repeat finished elements through a physical alias in either direction', async () => {
  // Map the first 2 MiB again at 4 MiB. A five-byte gap repeats a seed
  // across dword boundaries. At three bytes each load overlaps its own
  // store, so treating the gap as a repeating seed would be wrong.
  const addresses = Array.from({length: 32}, (_, i) => 0x70000 + 8 * i);
  const result = await runWords(`
    movq $0x83,0x3010
    mov $8200,%r12d
    movabs $0x0807060504030201,%rax
  again:
    add %r12,%rax
    mov %rax,0x70000
    mov $0x70000,%esi
    mov $0x470005,%edi
    mov $11,%ecx
    rep movsl
    std
    mov %rax,0x70078
    mov $0x47007c,%esi
    mov $0x70077,%edi
    mov $11,%ecx
    rep movsl
    mov %rax,0x700b8
    mov $0x700bc,%esi
    mov $0x4700b9,%edi
    mov $11,%ecx
    rep movsl
    mov $0x700f8,%edi
    mov $7,%ecx
    rep stosq
    cld
    dec %r12d
    jnz again
  `, addresses, 19, 107);
  assert.equal(result.context.gpr[7], 0x700c0n);
  assert.equal(result.words[25], result.context.gpr[0]);
});

test('split REP operands keep element order and exact credit across short grants', async () => {
  const result = await runWords(`
    mov $8200,%r12d
    movabs $0x0807060504030201,%rax
  again:
    add %r12,%rax
    mov $0x70feb,%edi
    mov $9,%ecx
    rep stosq
    mov $0x70feb,%esi
    mov $0x70fee,%edi
    mov $8,%ecx
    rep movsq
    std
    mov $0x71026,%esi
    mov $0x7201c,%edi
    mov $8,%ecx
    rep movsq
    cld
    dec %r12d
    jnz again
  `, Array.from({length: 8}, (_, i) => 0x71fe4 + 8 * i), 17, 31, 53);
  assert.equal(result.words[0], result.context.gpr[0]);
  assert.equal(result.context.gpr[6], 0x70fe6n);
  assert.equal(result.context.gpr[7], 0x71fdcn);
});

test('split grants wrap within each bank and check the second physical page', async () => {
  // Both pairs straddle grant slots 255 and 0. Only the source pair
  // has contiguous backing. Bytes in the hole must stay unchanged.
  const result = await runWords(`
    movq $0x4003,0x3010
    movq $0x70003,0x47f8
    movq $0x71003,0x4800
    movq $0x72003,0x4ff8
    movq $0x5003,0x3018
    movq $0x74003,0x5000
    movq $1234,0x73000
    movabs $0x0807060504030201,%rax
  again:
    add %rcx,%rax
    mov %rax,0x4ffffc
    movhps 0x4ffffc,%xmm0
    movhps %xmm0,0x5ffffc
    mov 0x5ffffc,%rbx
    dec %ecx
    jnz again
  `, [0x72ffc, 0x73000, 0x74000], 17);
  assert.equal(result.context.gpr[3], result.context.gpr[0]);
  assert.equal(result.words[1], 1234n);
  assert.equal(result.words[2], result.context.gpr[0]! >> 32n);
});

test('a funded diamond charges only the selected arm before a clock read', async () => {
  // Adding the skipped arm to a full u32 grant can wrap the biased local.
  const result = await runWords(`
    mov $0x70000,%edi
    mov $0x71000,%esi
    movq $3,(%rdi)
    movq $5,8(%rdi)
    xor %ebx,%ebx
  again:
    test $1,%ecx
    jz even
    mov (%rdi),%rdx
    add %rdx,%rbx
    mov %rbx,(%rsi)
    jmp join
  even:
    mov 8(%rdi),%rdx
    add %rdx,%rbx
  join:
    mov %rbx,8(%rsi)
    rdtsc
    add %rax,%r9
    dec %ecx
    jnz again
  `, [0x71000,0x71008], 17, 0xffffffff);
  assert.deepEqual(result.words, [64000n,64000n]);
  assert.equal(result.context.gpr[0], result.units - 4n);
});

test('permission for an invariant range cannot span a watched middle entry', async () => {
  const result = await runWords(`
    movl $11,0x70000
    movl $31,0x270000
    movq $0x200087,0x3018
    mov $0x670000,%edi
    mov (%rdi),%eax
    mov $0x3000,%esi
    mov $0x87,%edx
    xor %ebx,%ebx
  again:
    mov %rdx,16(%rsi)
    mov %rdx,24(%rsi)
    mov %rdx,32(%rsi)
    mov (%rdi),%eax
    add %rax,%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz again
  `, [0x3010,0x3018,0x3020], 23);
  assert.equal(result.context.gpr[3], 8000n * 42n);
  assert.deepEqual(result.words, [0x200087n,0x2000a7n,0x200087n]);
});

test('a range crossing a page keeps individual stores and live alias reads in order', async () => {
  const result = await runWords(`
    mov $0x70ffc,%edi
    mov %edi,%esi
  again:
    mov %ecx,(%rdi)
    mov (%rsi),%eax
    inc %eax
    mov %eax,4(%rdi)
    add 4(%rsi),%r8d
    dec %ecx
    jnz again
  `, [0x70ffc], 13);
  assert.deepEqual(result.words, [0x200000001n]);
  assert.equal(result.context.gpr[8], 16000n * 16003n / 2n);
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

const faultGate = (vector: number) => `
    mov $fault,%eax
    mov %ax,${0x6000 + 16 * vector}
    movw $16,${0x6002 + 16 * vector}
    movw $0x8e00,${0x6004 + 16 * vector}
    shr $16,%eax
    mov %ax,${0x6006 + 16 * vector}
    lidt idtr(%rip)
`;
const pageFaultGate = faultGate(14);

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

test('a split REP store faults after exactly the last complete element', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    movq $0x200085,0x3008
    mov 0x200000,%r10
    mov $0x1ffff5,%esi
    mov $-1,%rax
    mov $8200,%r12d
  again:
    mov $0x70ff5,%edi
    cmp $1,%r12d
    cmove %rsi,%rdi
    mov $3,%ecx
  fill:
    rep stosq
    dec %r12d
    jnz again
    hlt
  fault:
    mov (%rsp),%rbx
    mov 8(%rsp),%r13
    lea fill(%rip),%r14
  `, [0x1ffff5, 0x1ffffd], 13, 43);
  const r = result.context.gpr;
  assert.deepEqual([r[1], r[7], r[3], r[13]], [2n, 0x1ffffdn, 3n, r[14]]);
  assert.deepEqual(result.words, [0xffffffffffffffffn, 0n]);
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

test('a hot page fault reads CR2 in generated code like the owner', async () => {
  // Every lap faults at a different unmapped address. The handler sums
  // CR2, drops the error code and resumes after the three-byte load.
  const result = await runWords(`
    ${pageFaultGate}
    mov $0x1234,%eax
    mov %rax,%cr2
    mov %cr2,%r9
    xor %ebx,%ebx
  next:
    mov %ecx,%edi
    and $255,%edi
    shl $12,%edi
    add $0x400008,%edi
    mov (%rdi),%rax
    dec %ecx
    jnz next
    hlt
  fault:
    mov %cr2,%rax
    add %rax,%rbx
    add $8,%rsp
    addq $3,(%rsp)
    iretq
  `, []);
  const r = result.context.gpr;
  let sum = 0n;
  for (let c = 16000; c > 0; c--) sum += 0x400008n + (BigInt(c & 255) << 12n);
  assert.deepEqual([r[3], r[9]], [sum, 0x1234n]);
});

test('user CR2 and CR3 accesses fault even for a reload of the active root', async () => {
  // The handler skips each three-byte instruction, then stops at the
  // final CR2 read. The CR3 write would be a no-op in ring 0.
  const result = await runWords(`
    mov $fault,%eax
    mov %ax,0x60d0
    movw $16,0x60d2
    movw $0x8e00,0x60d4
    shr $16,%eax
    mov %ax,0x60d6
    lidt idtr(%rip)
    movq $0x60000,0x50004
    mov $0x38,%eax
    ltr %ax
    mov $0x5555,%eax
    mov %rax,%cr2
    mov $user,%esi
    mov $0x200000,%edi
    mov $(end_user-user),%ecx
    rep movsb
    mov $12000,%ecx
    mov $0x1000,%esi
    xor %eax,%eax
    xor %edx,%edx
    xor %ebx,%ebx
    pushq $0x2b
    pushq $0x300000
    pushq $2
    pushq $0x33
    pushq $0x200000
    iretq
  user:
    mov %cr2,%rax
    mov %cr3,%rdx
    mov %rsi,%cr3
    dec %ecx
    jnz user
    mov %cr2,%rdx
  end_user:
  fault:
    inc %ebx
    test %ecx,%ecx
    jz done
    add $8,%rsp
    addq $3,(%rsp)
    iretq
  done:
    mov %cr2,%r9
  `, []);
  const r = result.context.gpr;
  assert.deepEqual([r[0], r[2], r[3], r[9]], [0n, 0n, 36001n, 0x5555n]);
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

test('word streams recheck every read and write base after a mapping change', async () => {
  const result = await runWords(`
    mov $0x270000,%edi
    mov $0x271000,%esi
    mov $0x272000,%r8d
    mov $0x273000,%r9d
    mov $0x274000,%r10d
    movq $3,0x72000
    movq $5,0x273000
    movq $7,0x74000
    mov $0x87,%edx
    xor %ebx,%ebx
  remap:
    mov %rdx,0x3008
    addq $1,(%rdi)
    addq $2,(%rsi)
    add (%r8),%rbx
    add (%r9),%rbx
    add (%r10),%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz remap
  `, [0x70000,0x71000,0x270000,0x271000], 13);
  assert.equal(result.context.gpr[3], 8000n * (3n + 5n + 7n));
  assert.deepEqual(result.words, [8000n,16000n,8000n,16000n]);
});

test('a large mapping can disagree with both the image mask and the direct map', async () => {
  // The image and the direct map initially alias the same physical
  // page. Change only the image PMD without changing either VA.
  const r = await runWords(`
    movq $0x2003,0x1888
    movq $0x2003,0x1ff8
    movq $0x4003,0x2ff0
    movq $0x83,0x4000
    movabs $0xffff888000070000,%rdi
    movabs $0xffffffff80070000,%rsi
    xor %ebx,%ebx
  repeat:
    addq $1,(%rdi)
    addq $2,4096(%rsi)
    add (%rsi),%rbx
    cmp $8001,%ecx
    jne keep
    movq $0x200083,0x4000
  keep:
    dec %ecx
    jnz repeat
  `, [0x70000,0x71000,0x270000,0x271000], 17);
  assert.equal(r.context.gpr[3], 8000n * 8001n / 2n);
  assert.deepEqual(r.words, [16000n,16000n,0n,16000n]);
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

test('a generated region reads live selectors and restores flags after checked stack operations', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    xor %ebx,%ebx
  again:
    stc
    pushfq
    cli
    mov %cs,%eax
    mov %ss,%edx
    clc
    popfq
    adc %eax,%ebx
    mov %rbx,(%rdi)
    mov %rdx,8(%rdi)
    dec %ecx
    jnz again
  `, [0x70000,0x70008], 19);
  assert.equal(result.words[0], 16000n * 17n);
  assert.equal(result.context.gpr[4], 0x90000n);
});

test('half-vector moves preserve the other lane and touch only eight bytes', async () => {
  const result = await runWords(`
    movabs $0x1122334455667788,%rax
    mov %rax,0x70ff8
    mov %rax,0x70100
    mov %rax,0x70110
  again:
    mov %rcx,0x70001
    movhps 0x70ff8,%xmm10
    movlpd 0x70001,%xmm10
    movhpd %xmm10,0x70101
    movlps %xmm10,0x70109
    dec %ecx
    jnz again
  `, [0x70100, 0x70101, 0x70109, 0x70110], 17);
  assert.deepEqual(result.words, [0x2233445566778888n, 0x1122334455667788n, 1n, 0x1122334455667700n]);
});

test('a byte table scan observes stores into unread input and preserves each cut', async () => {
  // Key 2 changes the third byte from zero to 1. The other input
  // crosses a page before the terminator. The terminator also writes table[0].
  const result = await runWords(`
    mov $0x70000,%edx
    mov $0x70ffe,%edi
    movl $0x00000302,(%rdi)
    mov $6000,%r12d
    xor %ebx,%ebx
  again:
    movl $0x00000302,(%rdx)
    mov %rdx,%rsi
    test $1,%r12d
    cmovne %rdi,%rsi
  mark:
    movzbl (%rsi),%ecx
    add $1,%rsi
    movb $1,(%rdx,%rcx)
    test %cl,%cl
    jne mark
    add %rsi,%rbx
    dec %r12
    jnz again
  `, [0x70000, 0x70ffe], 61, 4093);
  assert.equal(result.context.gpr[3], 3000n * (0x70005n + 0x71001n));
  assert.deepEqual(result.words, [0x01010301n, 0x302n]);
});

test('a byte table scan stops at the first unreadable byte with the final nonzero key', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    mov $0x72000,%edx
    mov $0x70000,%edi
    mov $0x3ffff8,%r8d
    movq $-1,(%rdi)
    movq $-1,(%r8)
    lea mark(%rip),%r12
    mov $6000,%ebx
  again:
    mov %rdi,%rsi
    cmp $1,%ebx
    cmove %r8,%rsi
  mark:
    movzbl (%rsi),%ecx
    add $1,%rsi
    movb $7,(%rdx,%rcx)
    test %cl,%cl
    jne mark
    dec %ebx
    jnz again
    hlt
  fault:
    mov 8(%rsp),%r13
    mov %cr2,%r14
  `, [0x72000, 0x720ff], 73);
  const r = result.context.gpr;
  assert.deepEqual([r[1],r[6],r[13],r[14]], [255n, 0x400000n, r[12], 0x400000n]);
  assert.deepEqual(result.words, [7n, 7n]);
});

test('packed arithmetic forwards updated lanes, masks and reversed operands at every cut', async () => {
  const result = await runWords(`
    xor %ebx,%ebx
  again:
    mov %rcx,0x70000
    movdqu 0x70000,%xmm8
    cmp $5,%ecx
    pxor %xmm3,%xmm3
    pcmpeqb %xmm3,%xmm3
    pxor %xmm15,%xmm15
    por %xmm3,%xmm15
    pandn %xmm15,%xmm8
    pxor %xmm8,%xmm15
    pmovmskb %xmm8,%r8d
    adc $0,%ebx
    movdqu %xmm8,0x71000
    movdqu %xmm15,0x71010
    dec %ecx
    jnz again
  `, [0x71000, 0x71008, 0x71010, 0x71018], 17, 251);
  assert.equal(result.context.gpr[3], 4n);
  assert.equal(result.context.gpr[8], 65535n);
  assert.deepEqual(result.words, [0xfffffffffffffffen, 0xffffffffffffffffn, 1n, 0n]);
});

test('an interleaved vector fault commits the preceding halves in order', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    mov $0x70000,%edi
    mov $0x71000,%esi
    mov $0x3ffff8,%r8d
    movq $19,(%r8)
    movq $37,(%rsi)
    lea third(%rip),%r12
  again:
    movq %rcx,8(%rdi)
    movq %rcx,8(%rsi)
    cmp $1,%ecx
    cmove %r8,%rdi
    movlpd (%rdi),%xmm1
    movlpd (%rsi),%xmm2
  third:
    movhpd 8(%rdi),%xmm1
    movhpd 8(%rsi),%xmm2
    dec %ecx
    jnz again
    hlt
  fault:
    mov 8(%rsp),%r13
    mov %cr2,%r14
    movdqu %xmm1,0x72000
    movdqu %xmm2,0x72010
  `, [0x72000, 0x72008, 0x72010, 0x72018], 23);
  const r = result.context.gpr;
  assert.deepEqual([r[13], r[14]], [r[12], 0x400000n]);
  assert.deepEqual(result.words, [19n, 2n, 37n, 2n]);
});

test('interleaved half loads share addresses and keep flags through a vector comparison', async () => {
  const result = await runWords(`
    mov $0x70ff8,%edi
    mov $0x72000,%esi
    movq $1,8(%rdi)
    xor %ebx,%ebx
  again:
    mov %rcx,(%rdi)
    mov %rcx,(%rsi)
    cmp $5,%ecx
    movlpd (%rdi),%xmm1
    movlpd (%rsi),%xmm2
    movhpd 8(%rdi),%xmm1
    movhpd 8(%rsi),%xmm2
    pcmpeqb %xmm2,%xmm1
    pmovmskb %xmm1,%edx
    adc %edx,%ebx
    dec %ecx
    jnz again
  `, [0x70ff8, 0x71000], 19);
  assert.equal(result.context.gpr[3], 16000n * 0xfeffn + 4n);
  assert.deepEqual(result.words, [1n, 1n]);
});

test('contiguous XMM moves replay through the precise faulting load or store', async () => {
  for (const load of [false, true]) {
    const result = await runWords(`
      ${pageFaultGate}
      mov $0x70ff0,%edi
      mov $0x3ffff0,%esi
      movq $37,(%rsi)
      movq $11,16(%rdi)
      lea last(%rip),%r12
    again:
      movq %rcx,%xmm1
      movq %rcx,%xmm2
      cmp $1,%ecx
      cmove %rsi,%rdi
      ${load ? 'movdqu (%rdi),%xmm1' : 'movdqu %xmm1,(%rdi)'}
    last:
      ${load ? 'movdqa 16(%rdi),%xmm2' : 'movdqa %xmm2,16(%rdi)'}
      dec %ecx
      jnz again
      hlt
    fault:
      mov 8(%rsp),%r13
      mov %cr2,%r14
      movdqu %xmm1,0x72000
      movdqu %xmm2,0x72010
    `, [0x3ffff0, 0x72000, 0x72010, 0x71000], 23);
    const r = result.context.gpr;
    assert.deepEqual([r[13], r[14]], [r[12], 0x400000n]);
    assert.deepEqual(result.words, load ? [37n, 37n, 1n, 11n] : [1n, 1n, 1n, 2n]);
  }
});

test('a later aligned vector move faults after an unaligned move commits', async () => {
  const result = await runWords(`
    ${faultGate(13)}
    mov $0x70000,%edi
    mov $0x72001,%esi
    lea last(%rip),%r12
  again:
    movq %rcx,%xmm0
    cmp $1,%ecx
    cmove %rsi,%rdi
    movups %xmm0,(%rdi)
  last:
    movaps %xmm0,16(%rdi)
    dec %ecx
    jnz again
    hlt
  fault:
    mov 8(%rsp),%r13
  `, [0x72001, 0x72011], 17);
  assert.equal(result.context.gpr[13], result.context.gpr[12]);
  assert.deepEqual(result.words, [1n, 0n]);
});

test('a generated vector scan uses live addresses and commits split accesses exactly once', async () => {
  const result = await runWords(`
    mov $0x70ffc,%edi
    movabs $0x1200340056007800,%rax
    mov %rax,(%rdi)
    movq $0,8(%rdi)
  again:
    pxor %xmm0,%xmm0
    movdqu (%rdi),%xmm1
    pcmpeqb %xmm0,%xmm1
    pmovmskb %xmm1,%ebx
    movdqu %xmm1,32(%rdi)
    movhps (%rdi),%xmm0
    movhps %xmm0,48(%rdi)
    bswap %rax
    bswap %ebx
    mov %rax,56(%rdi)
    dec %ecx
    jnz again
  `, [0x7101c,0x71024,0x7102c,0x71034], 17);
  assert.equal(result.context.gpr[3], 0x55ff0000n);
  assert.deepEqual(result.words, [0x00ff00ff00ff00ffn, 0xffffffffffffffffn,
    0x1200340056007800n, 0x1200340056007800n]);
});

test('adjacent field reads preserve guest order, signs and the exact faulting address', async () => {
  const result = await runWords(`
    ${pageFaultGate}
    mov $0x70000,%edi
    movl $0x1234ff80,(%rdi)
    mov $0x3ffffe,%esi
    movw $0x8877,(%rsi)
    lea last(%rip),%r12
    xor %ebx,%ebx
  again:
    cmp $1,%ecx
    cmove %rsi,%rdi
    movsbl 1(%rdi),%eax
    movzbl (%rdi),%edx
  last:
    movzwl 2(%rdi),%r8d
    add %rax,%rbx
    add %rdx,%rbx
    dec %ecx
    jnz again
    hlt
  fault:
    mov 8(%rsp),%r13
    mov %cr2,%r14
  `, [0x70000], 23);
  const r = result.context.gpr;
  assert.deepEqual([r[0],r[2],r[8],r[13],r[14]], [0xffffff88n,0x77n,0x1234n,r[12],0x400000n]);
  assert.equal(r[3], 15999n * (0xffffffffn + 0x80n));
});

test('a field read that replaces its address register ends the shared access', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movl $0x71000,(%rdi)
    movl $11,4(%rdi)
    movl $33,0x71004
    xor %ebx,%ebx
  again:
    mov %rdi,%rax
    mov (%rax),%eax
    mov 4(%rax),%edx
    add %rdx,%rbx
    dec %ecx
    jnz again
  `, [], 13);
  assert.equal(result.context.gpr[3], 16000n * 33n);
});

test('recurring return PCs stay in one grant across blocks and between bindings', async () => {
  for (const [sites, prime] of [[2, false], [3, false], [3, true]] as const) {
    const laps = 100000;
    // Compile the callee from a different loop before reaching the measured sites.
    const prelude = prime ? `
      mov $9000,%esi
    warm:
      call step
      dec %esi
      jnz warm
    ` : '';
    const image = longMode(`
      mov $0x90000,%esp
      ${prelude}
      mov $${laps},%ecx
      xor %ebx,%ebx
    again:
      ${'call step\n'.repeat(sites)}
      dec %ecx
      jnz again
      hlt
    step:
      inc %ebx
      ret
    `);
    async function run(grant: number) {
      const cpu = await startMachine(module, {image, ramBytes});
      try {
        let before = cpu.work();
        for (;;) {
          const stop = cpu.run(grant);
          if (stop.code === STOP.halt) break;
          if (stop.code === STOP.compile) {
            assert(await cpu.compilePending());
            before = cpu.work();
          } else assert.equal(stop.code, STOP.budget);
          assert(cpu.work().units < 2000000n);
        }
        const w = cpu.work();
        if (grant === 2000000) {
          // Count the crossing after the last binding, independently
          // of how many scalar observations were needed to acquire it.
          assert(w.compiledRetired - before.compiledRetired > 700000n);
          assert.equal(w.compiledEntries - before.compiledEntries, 1n);
          if (prime) assert(w.regionBuilds > 1n);
          else assert.equal(w.regionBuilds, 1n);
        }
        const ctx = cpu.context();
        assert.equal(ctx.gpr[3], BigInt(sites * laps));
        assert.equal(ctx.gpr[4], 0x90000n);
        return [ctx, w.units, w.retired];
      } finally { cpu.discard(); }
    }
    assert.deepEqual(await run(2000000), await run(257));
  }
});

test('a memory PUSH and POP continue only after both live stack accesses succeed', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movq $1,(%rdi)
  again:
    pushq (%rdi)
    popq 8(%rdi)
    incq (%rdi)
    dec %ecx
    jnz again
  `, [0x70000, 0x70008], 11);
  assert.deepEqual(result.words, [16001n, 16000n]);
  assert.equal(result.context.gpr[4], 0x90000n);
});

test('a missing target in a different PC window rebases before its first fetch', async () => {
  const result = await runWords(`
    movl $0x3007,0x2020
    lea again(%rip),%rax
    movabs $0x100000000,%rdx
    lea done(%rip),%rsi
    add %rdx,%rsi
  again:
    dec %ecx
    cmovz %rsi,%rax
    jmp *%rax
  done:
    mov $37,%ebx
  `, []);
  assert.equal(result.context.gpr[3], 37n);
  assert(result.context.pc > 0xffffffffn);
});

test('indirect calls distinguish targets with identical low 32 bits across grant cuts', async () => {
  // Map the next 4 GiB window to a different physical page. Both
  // destinations hash to one slot and return to the same instruction.
  const result = await runWords(`
    movq $0x4007,0x2020
    movq $0x200087,0x4000
    lea low(%rip),%rsi
    mov $0x180000,%edi
    mov $(high-low),%ecx
    rep movsb
    lea high(%rip),%rsi
    mov $0x380000,%edi
    mov $(finished-high),%ecx
    rep movsb
    mov $0x180000,%r8d
    movabs $0x100000000,%r9
    mov $16000,%ecx
    xor %ebx,%ebx
  again:
    call *%r8
    mov %ebx,0x70000(,%rcx,4)
    xor %r9,%r8
    dec %ecx
    jnz again
    jmp finished
  low:
    add $1,%ebx
    ret
  high:
    add $101,%ebx
    ret
  finished:
  `, [0x70000], 17, 257);
  assert.equal(result.context.gpr[3], 8000n * 102n);
  assert.equal(result.context.gpr[4], 0x90000n);
});

test('indirect calls replace colliding links and reach both ends of the slot table', async () => {
  // The low 14 bits XOR the next 14 give 0, 0x3fff and 0.
  // Two distinct targets therefore compete for the first slot.
  const result = await runWords(`
    lea functions(%rip),%rsi
    mov $0x180060,%edi
    mov $4,%ecx
    rep movsb
    mov $0x183f9f,%edi
    mov $4,%ecx
    rep movsb
    mov $0x184061,%edi
    mov $4,%ecx
    rep movsb
    lea targets(%rip),%rsi
    mov $16000,%ecx
    xor %ebx,%ebx
  again:
    mov %ecx,%eax
    and $3,%eax
    call *(%rsi,%rax,8)
    mov %ebx,0x70000(,%rcx,4)
    dec %ecx
    jnz again
    jmp finished
  targets:
    .quad 0x180060,0x183f9f,0x184061,0x183f9f
  functions:
    add $1,%ebx
    ret
    add $5,%ebx
    ret
    add $9,%ebx
    ret
  finished:
  `, [0x70000], 17, 257);
  assert.equal(result.context.gpr[3], 80000n);
  assert.equal(result.context.gpr[4], 0x90000n);
});

test('interior laps retain the first read, last store and every partial observation', async () => {
  for (const word of ['movzbl (%rdi),%esi', 'mov %rax,(%rdi)', 'movzbl (%rdi,%rsi),%esi']) {
    const result = await runWords(`
      mov $0x70000,%edi
      movq $1,(%rdi)
      xor %esi,%esi
      mov $1,%eax
      mov $2,%ebx
      mov $3,%edx
      mov $4,%r8d
    again:
      ${word}
      add %rbx,%rax
      add %rdx,%rbx
      add %r8,%rdx
      add %rax,%r8
      dec %ecx
      jnz again
    `, [0x70000], 10007);
    assert.equal(result.context.gpr[6], word === 'movzbl (%rdi),%esi' ? 1n : 0n);
  }
});

test('a three-step read cycle keeps the remainder and any per-lap consumer', async () => {
  for (const consumed of [false, true]) {
    const result = await runWords(`
      mov $0x70000,%edi
      movq $0x201,(%rdi)
      xor %esi,%esi
      xor %eax,%eax
    again:
      movzbl (%rdi,%rsi),%esi
      add ${consumed ? '%rsi' : '$1'},%rax
      dec %ecx
      jnz again
    `, [0x70000], 10007);
    assert.equal(result.context.gpr[6], 1n);
    assert.equal(result.context.gpr[0], 16000n);
  }
});

test('timed and privileged operands keep their ordinal across partial blocks', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movq $37,(%rdi)
    mov $0x8fff8,%ebp
    mov %rbp,(%rbp)
  again:
    leave
    mov %cr3,%rbx
    mov %rbx,%cr3
    invlpg (%rdi)
    add (%rdi),%r8
    rdtsc
    add %rax,%r9
    dec %ecx
    jnz again
  `, [0x70000, 0x8fff8], 113);
  assert.equal(result.context.gpr[3], 0x1000n);
  assert.equal(result.context.gpr[4], 0x90000n);
  assert.equal(result.context.gpr[8], 37n * 16000n);
  assert.equal(result.context.gpr[0], result.units - 4n);
});

test('CR3 reads observe owner writes even when only the low bits change', async () => {
  const result = await runWords(`
    xor %ebx,%ebx
  again:
    mov %cr3,%rax
    xor $8,%eax
    mov %rax,%cr3
    mov %cr3,%rdx
    mov %rdx,%cr3
    add %rdx,%rbx
    dec %ecx
    jnz again
  `, [], 13, 53);
  assert.equal(result.context.gpr[3], (0x1000n + 0x1008n) * 8000n);
});

test('a completed register lap or diamond hands its remaining grant to an earlier binding', async () => {
  for (const arm of ['', 'test $1,%edi\n jz tail']) {
    const image = longMode(`
      xor %ebx,%ebx
      xor %esi,%esi
      mov $10000,%ecx
      jmp target
    again:
      ${arm}
      inc %esi
    tail:
      dec %edi
      jnz again
    target:
      inc %ebx
      dec %ecx
      jnz target
      cmp $20000,%ebx
      je done
      mov $10000,%ecx
      mov $50000,%edi
      jmp again
    done:
      hlt
    `);
    async function run(grant: number) {
      const cpu = await startMachine(module, {image, ramBytes});
      try {
        let before = cpu.work();
        for (;;) {
          const stop = cpu.run(grant);
          if (stop.code === STOP.halt) break;
          if (stop.code === STOP.compile) {
            assert(await cpu.compilePending());
            before = cpu.work();
          } else assert.equal(stop.code, STOP.budget);
          assert(cpu.work().units < 400000n);
        }
        const w = cpu.work();
        if (grant === 400000) {
          assert.equal(w.regionBuilds, 2n);
          assert(w.compiledRetired - before.compiledRetired > 100000n);
          assert.equal(w.compiledEntries - before.compiledEntries, 1n);
        }
        const ctx = cpu.context();
        assert.equal(ctx.gpr[3], 20000n);
        assert.equal(ctx.gpr[6], arm ? 25000n : 50000n);
        return [ctx, w.units, w.retired];
      } finally { cpu.discard(); }
    }
    assert.deepEqual(await run(400000), await run(97));
  }
});

test('upper-half code never reuses a lower link under another root', async () => {
  // Two roots map 0x200000 to different code. The upper-half caller's
  // ticket does not change with the lower root, so its link into the
  // lower window must be checked under the lower window's ticket.
  const {result} = await runWordsWork(`
    movq $0x14003,0x1ff8
    movq $0x3003,0x14ff0
    movq $0x11007,0x10000
    movq $0x14003,0x10ff8
    movq $0x12007,0x11000
    movq $0x83,0x12000
    movq $0x13007,0x12008
    movq $0x300007,0x13000
    lea one(%rip),%rsi
    mov $0x200000,%edi
    mov $(end_one-one),%ecx
    rep movsb
    lea hundred(%rip),%rsi
    mov $0x300000,%edi
    mov $(end_hundred-hundred),%ecx
    rep movsb
    lea back(%rip),%r12
    add $-0x80000000,%r12
    mov $0x1000,%r14d
    mov $0x10000,%r15d
    xor %ebx,%ebx
    mov $6000,%r13d
    jmp *%r12
  one:
    add $1,%rbx
    jmp *%r12
  end_one:
  hundred:
    add $100,%rbx
    jmp *%r12
  end_hundred:
  back:
    dec %r13d
    js finished
    mov %r14,%rax
    mov %r15,%r14
    mov %rax,%r15
    mov %r14,%cr3
    mov $0x200000,%eax
    jmp *%rax
  finished:
  `, []);
  assert.equal(result.context.gpr[3], 3000n * 101n);
});

test('kernel links survive a new user address space on every lap', async () => {
  // The kernel runs in the upper half and dispatches through a table on
  // each lap. Three roots share it and the user code, so every switch
  // starts a new lower generation. Kernel links reached from user code
  // continue in the kernel's own table under the kernel's ticket.
  const {result, resolutions} = await runWordsWork(`
    movq $0x14003,0x1ff8
    movq $0x3003,0x14ff0
    movq $0x2007,0x10000
    movq $0x14003,0x10ff8
    movq $0x2007,0x11000
    movq $0x14003,0x11ff8
    lea user(%rip),%rsi
    mov $0x200000,%edi
    mov $(end_user-user),%ecx
    rep movsb
    mov $0xc0000081,%ecx
    mov $0x00230010,%edx
    xor %eax,%eax
    wrmsr
    inc %ecx
    lea service(%rip),%rax
    add $-0x80000000,%rax
    mov %rax,%rdx
    shr $32,%rdx
    wrmsr
    lea table(%rip),%r12
    add $-0x80000000,%r12
    mov $0x1000,%r14d
    mov $0x10000,%r15d
    mov $0x11000,%ebp
    xor %ebx,%ebx
    xor %edx,%edx
    xor %esi,%esi
    mov $3000,%r13d
    mov $0x200000,%ecx
    mov $2,%r11d
    sysretq
  user:
    mov $5,%r8d
  spin:
    inc %rsi
    dec %r8d
    jnz spin
    syscall
  end_user:
  service:
    inc %ebx
    xor %r10d,%r10d
  calls:
    lea (%r12,%r10,8),%rax
    call *%rax
    inc %r10d
    cmp $8,%r10d
    jne calls
    dec %r13d
    jz finished
    mov %r14,%rax
    mov %r15,%r14
    mov %rbp,%r15
    mov %rax,%rbp
    mov %r14,%cr3
    mov $0x200000,%ecx
    mov $2,%r11d
    sysretq
    .balign 8
  table:
    add $1,%rdx
    ret
    .balign 8
    add $2,%rdx
    ret
    .balign 8
    add $3,%rdx
    ret
    .balign 8
    add $4,%rdx
    ret
    .balign 8
    add $5,%rdx
    ret
    .balign 8
    add $6,%rdx
    ret
    .balign 8
    add $7,%rdx
    ret
    .balign 8
    add $8,%rdx
    ret
    .balign 8
  finished:
  `, []);
  const r = result.context.gpr;
  assert.deepEqual([r[3], r[6], r[2]], [3000n, 15000n, 3000n * 36n]);
  // One user link per lap is new under the new root. Checking kernel
  // links by the user ticket resolved two per lap.
  assert(resolutions < 3000n * 3n / 2n, `${resolutions} resolutions`);
});

test('page grants return with their address space and see a store made while it was away', async () => {
  // Two roots share their upper half and the code, and map 0x400000 to
  // pages of their own. Each lap reads and writes that page, then switches.
  // Every 64th lap the absent root gets another page through its table.
  // Two accesses of each kind per lap leave a grant behind.
  const {context, words} = await runWords(`
    movq $0x15007,0x3010
    movq $0x11007,0x10000
    movq $0x12007,0x11000
    movq $0x83,0x12000
    movq $0x200087,0x12008
    movq $0x16007,0x12010
    movq $0x20007,0x15000
    movq $0x21007,0x16000
    mov $0x1000,%r14d
    mov $0x10000,%r15d
    mov $0x16000,%r8d
    mov $0x15000,%r9d
    mov $0x400000,%esi
    xor %ebx,%ebx
    mov $4000,%ecx
  loop:
    mov (%rsi),%rax
    mov %rcx,8(%rsi)
    add %rax,%rbx
    add 8(%rsi),%rax
    mov %rax,(%rsi)
    test $63,%cl
    jnz same
    xorq $0x2000,(%r8)
  same:
    xchg %r14,%r15
    xchg %r8,%r9
    mov %r14,%cr3
    dec %ecx
    jnz loop
  `, [0x20000, 0x21000, 0x22000, 0x23000], 19);
  assert.equal(words.reduce((a, b) => a + b, 0n), 4000n * 4001n / 2n);
  assert(context.gpr[3]! > 0n);
});

test('a store to one shared kernel entry is compared again at the next root load', async () => {
  // The roots agree in the upper half until a lap changes one of them.
  // The high address must then follow the table of the active root.
  const {words} = await runWords(`
    movq $0x2023,0x1ff8
    movq $0x2023,0x10ff8
    movq $0x2007,0x10000
    movq $0x3027,0x2ff8
    movq $0x3027,0x13ff8
    movq $0x14027,0x13ff8
    movq $0x15007,0x3010
    movq $0x16007,0x14010
    movq $0x20007,0x15000
    movq $0x21007,0x16000
    mov $0x1000,%r14d
    mov $0x10000,%r15d
    mov $0xffffffffc0400000,%rsi
    mov $4000,%ecx
  loop:
    addq $1,(%rsi)
    test $63,%cl
    jnz same
    xorq $0x11000,0xff8(%r15)
  same:
    xchg %r14,%r15
    mov %r14,%cr3
    dec %ecx
    jnz loop
  `, [0x20000, 0x21000], 19);
  assert.equal(words[0]! + words[1]!, 4000n);
  assert(words[1]! > 0n);
});

test('FXSAVE and FXRSTOR in generated code carry the live vector state', async () => {
  const {context, words} = await runWords(`
    mov $0x20000,%esi
    mov $0x20200,%edi
    xor %ebx,%ebx
    fninit
  loop:
    movq %rcx,%xmm3
    fxsave (%rsi)
    pxor %xmm3,%xmm3
    fxsave (%rdi)
    fxrstor (%rsi)
    movq %xmm3,%rax
    add %rax,%rbx
    xchg %rsi,%rdi
    dec %ecx
    jnz loop
  `, [0x20000 + 208, 0x20200 + 208], 19);
  assert.equal(context.gpr[3], 16000n * 16001n / 2n);
  assert.deepEqual(words, [0n, 1n]);
});

test('a live transfer across PC windows needs no fresh budget or re-entry', async () => {
  const image = longMode(`
    mov $0x90000,%esp
    movl $0x3007,0x2020
    movabs $0x100000000,%rdx
    lea high(%rip),%rsi
    add %rdx,%rsi
    lea low(%rip),%rdi
    mov $50000,%ecx
  low:
    add $1,%ebx
    jmp *%rsi
  high:
    add $2,%ebx
    dec %ecx
    jz done
    jmp *%rdi
  done:
    hlt
  `);
  async function run(grant: number) {
    const cpu = await startMachine(module, {image, ramBytes});
    try {
      let before = cpu.work();
      for (;;) {
        const stop = cpu.run(grant);
        if (stop.code === STOP.halt) break;
        if (stop.code === STOP.compile) {
          assert(await cpu.compilePending());
          before = cpu.work();
        } else assert.equal(stop.code, STOP.budget);
        assert(cpu.work().units < 400000n);
      }
      const w = cpu.work();
      if (grant === 400000) {
        assert(w.regionBuilds >= 2n);
        assert(w.compiledRetired - before.compiledRetired > 100000n);
        assert.equal(w.compiledEntries - before.compiledEntries, 1n);
      }
      const ctx = cpu.context();
      assert.equal(ctx.gpr[3], 150000n);
      assert(ctx.pc > 0xffffffffn);
      return [ctx, w.units, w.retired];
    } finally { cpu.discard(); }
  }
  assert.deepEqual(await run(400000), await run(97));
});

test('interrupt return checks the live frame and preserves the STI shadow at cuts', async () => {
  const result = await runWords(`
    mov %rsp,%rbx
    lea resumed(%rip),%rdi
    xor %esi,%esi
  again:
    sti
    cli
    swapgs
    swapgs
    pushq $24
    push %rbx
    pushfq
    pushq $16
    push %rdi
    iretq
  resumed:
    inc %esi
    dec %ecx
    jnz again
  `, [0x8ffe0, 0x8fff0], 113);
  assert.equal(result.context.gpr[4], 0x90000n);
  assert.equal(result.context.gpr[6], 16000n);
  assert.equal(result.context.rflags & 512n, 0n);
});

test('IRETQ reads a changing frame on either side of a page cut', async () => {
  const result = await runWords(`
    mov %rsp,%rbx
    lea resumed(%rip),%rdi
    xor %esi,%esi
  again:
    mov %ecx,%eax
    and $1,%eax
    lea (%rbx,%rax,8),%rsp
    pushq $24
    push %rbx
    bt $1,%ecx
    pushfq
    pushq $16
    push %rdi
    iretq
  resumed:
    adc $0,%esi
    dec %ecx
    jnz again
  `, [0x8fff8, 0x90000], 83);
  assert.equal(result.context.gpr[4], 0x90000n);
  assert.equal(result.context.gpr[6], 8000n);
});

test('scalar vector transfers, lane shuffles and the signed high word agree at cuts', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movabs $0xffeeddccbbaa9988,%rax
    mov %rax,(%rdi)
    mov $0x12345678,%ebx
  again:
    movq (%rdi),%xmm0
    movd %ebx,%xmm1
    punpcklbw %xmm1,%xmm0
    punpcklwd %xmm0,%xmm1
    pshufd $0x4e,%xmm1,%xmm2
    punpckhqdq %xmm2,%xmm1
    movq %xmm0,8(%rdi)
    movd %xmm1,%esi
    add %rsi,%r9
    cqto
    dec %ecx
    jnz again
  `, [0x70000, 0x70008], 137);
  assert.equal(result.context.gpr[2], 0xffffffffffffffffn);
  assert.equal(result.words[1], 0x12bb34aa56997888n);
});

test('checked selector and memory shifts use the live flags and the current page', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    movq $24,(%rdi)
    mov $16,%esi
    xor %ebx,%ebx
  again:
    verw (%rdi)
    jnz failed
    verr %si
    jnz failed
    verw %si
    jz failed
    movw $-3,8(%rdi)
    sarw $1,8(%rdi)
    adc $0,%ebx
    dec %ecx
    jnz again
    jmp passed
  failed:
    ud2
  passed:
  `, [0x70008], 71);
  assert.equal(result.words[0], 0xfffen);
  assert.equal(result.context.gpr[3], 16000n);
});

test('CPUID and the MSR pair use the live register lanes across generated blocks', async () => {
  const result = await runWords(`
    mov %ecx,%r12d
  loop:
    xor %eax,%eax
    cpuid
    mov %eax,%r8d
    mov %ebx,%r9d
    mov %ecx,%r10d
    mov %edx,%r11d
    mov $0xc0000100,%ecx
    mov $0x87654321,%eax
    mov $0x1234,%edx
    wrmsr
    xor %eax,%eax
    xor %edx,%edx
    rdmsr
    dec %r12d
    jnz loop
  `, [], 19);
  const r = result.context.gpr;
  assert.deepEqual(r.slice(8, 12), [0x16n, 0x756e6547n, 0x6c65746en, 0x49656e69n]);
  assert.equal(r[0], 0x87654321n);
  assert.equal(r[2], 0x1234n);
});

test('an IRETQ that restores RF clears it after one instruction in generated code', async () => {
  // A fault frame carries RF. RF only shields the next instruction: the
  // following INT3 saves clear flags, and the calls between them keep
  // using linked successors instead of one grant per transfer.
  const {result, entries} = await runWordsWork(`
    mov $handler,%eax
    mov %ax,0x6030
    movw $16,0x6032
    movw $0x8e00,0x6034
    shr $16,%eax
    mov %ax,0x6036
    lidt idtr(%rip)
    xor %ebx,%ebx
    xor %r11d,%r11d
    lea callee(%rip),%r12
    jmp again
  handler:
    or 16(%rsp),%r11
    orq $0x10000,16(%rsp)
    iretq
  callee:
    add %ecx,%ebx
    mov $0x70000,%edi
    mov %ecx,%eax
    mov %ecx,%r8d
    and $7,%ecx
    inc %ecx
    rep stosb
    mov %r8d,%ecx
    ret
  again:
    int3
    call *%r12
    call *%r12
    dec %ecx
    jnz again
  `, [0x70000]);
  assert.equal(result.context.gpr[3], 16000n * 16001n);
  assert.equal(result.context.gpr[11]! & 0x10000n, 0n);
  assert.equal(result.context.rflags & 0x10000n, 0n);
  // A kept RF ended every grant at its next linked transfer: 43,586.
  assert(entries < 2n * 16000n, `${entries} generated entries`);
});

test('nested calls and INT3 return through the live stack, including redirected returns', async () => {
  const result = await runWords(`
    mov $handler,%eax
    mov %ax,0x6030
    movw $16,0x6032
    movw $0x8e00,0x6034
    shr $16,%eax
    mov %ax,0x6036
    lidt idtr(%rip)
    lea called(%rip),%r12
    xor %esi,%esi
    xor %edi,%edi
    xor %ebx,%ebx
    jmp loop
  handler:
    inc %esi
    cmp $2,%ecx
    jne leave_gate
    lea redirected(%rip),%rax
    mov %rax,(%rsp)
  leave_gate:
    iretq
  called:
    int3
    inc %edi
  redirected:
    cmp $1,%ecx
    jne normal
    lea changed(%rip),%rax
    mov %rax,(%rsp)
  normal:
    ret
  wrapper:
    call *%r12
    inc %ebx
  changed:
    ret
  loop:
    call wrapper
    dec %ecx
    jnz loop
  `, [0x8fff0, 0x8fff8], 17, 113);
  assert.equal(result.context.gpr[4], 0x90000n);
  assert.equal(result.context.gpr[6], 16000n);
  assert.equal(result.context.gpr[7], 15999n); // IRETQ skipped one INC
  assert.equal(result.context.gpr[3], 15999n); // RET skipped another
});

test('a generated syscall return checks RCX and resumes at user privilege', async () => {
  const image = longMode(`
    mov $0xc0000081,%ecx
    mov $0x00230010,%edx
    xor %eax,%eax
    wrmsr
    inc %ecx
    xor %edx,%edx
    mov $service,%eax
    wrmsr
    mov $fault,%eax
    mov %ax,0x60d0
    movw $16,0x60d2
    movw $0x8e00,0x60d4
    shr $16,%eax
    mov %ax,0x60d6
    lidt idtr(%rip)
    lea resume(%rip),%r12
    movabs $0x800000000000,%rdx
    mov $user,%esi
    mov $0x200000,%edi
    mov $(end_user-user),%ecx
    rep movsb
    mov $14000,%ebx
    pushq $0x2b
    pushq $0x300000
    pushq $2
    pushq $0x33
    pushq $0x200000
    iretq
  user:
    stc
    syscall
    jnc failed
    dec %ebx
    jmp user
  end_user:
  service:
    cmp $0x200003,%rcx
    jne failed
    test $1,%r11
    jz failed
    test %ebx,%ebx
    cmovz %rdx,%rcx
    mov $0x2b,%edi
    verw %di
    jnz failed
  resume:
    sysretq
  failed:
    ud2
  fault:
    mov 8(%rsp),%r13
    mov 16(%rsp),%r14
    hlt
  `);
  async function run(bind: boolean, grant: number) {
    const cpu = await startMachine(module, {image, ramBytes});
    try {
      for (;;) {
        const stop = cpu.run(grant);
        if (stop.code === STOP.compile) {
          if (bind) assert(await cpu.compilePending());
        } else if (stop.code !== STOP.budget) {
          assert.equal(stop.code, STOP.halt);
          break;
        }
        assert(cpu.work().units < 200000n + 6n * 14001n); // Six continuation checks per call.
      }
      const r = cpu.context().gpr;
      assert.equal(r[3], 0n);
      assert.equal(r[13], r[12]); // noncanonical RCX faults at SYSRET
      assert.equal(r[14], 16n);   // before changing CS to the user selector
      if (bind) assert(cpu.work().compiledRetired > 20000n);
      else assert.equal(cpu.work().compiledRetired, 0n);
      return [cpu.context(), cpu.work().units, cpu.work().retired];
    } finally { cpu.discard(); }
  }
  const scalar = await run(false, 1);
  assert.deepEqual(await run(true, 200000), scalar);
  assert.deepEqual(await run(true, 53), scalar);
});

test('distinct page streams keep live bytes through aliasing, short cuts and remapping', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    mov $0x71000,%esi
    mov $0x72000,%r10d
    mov $0x73000,%r11d
    mov $0x270000,%r12d
    mov $0x87,%edx
    movq $11,(%rdi)
    movq $2,(%rsi)
    movq $3,(%r10)
    movq $4,(%r11)
    movq $31,(%r12)
    xor %ebx,%ebx
  again:
    mov %rdx,0x3008
    mov (%rdi),%rax
    add (%rsi),%rax
    add (%r10),%rax
    add (%r11),%rax
    add (%r12),%rax
    mov %rax,8(%r12)
    mov %rcx,8(%rsi)
    mov %rcx,8(%r10)
    add 8(%r12),%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz again
  `, [0x70008,0x270008,0x71008,0x72008], 17, 101);
  assert.equal(result.context.gpr[3], 8000n * (31n + 51n));
  assert.deepEqual(result.words, [31n,51n,1n,1n]);
});

test('page grants distinguish colliding pages and exact windows through owner calls', async () => {
  const r = await runWords(`
    mov $0x70000,%edi
    mov $0x170000,%esi
    movq $3,(%rdi)
    movq $7,(%rsi)
    xor %ebx,%ebx
  next:
    mov (%rdi),%rax
    add (%rsi),%rax
    mov %rax,8(%rdi)
    mov %rcx,8(%rsi)
    add 8(%rdi),%rbx
    add 8(%rsi),%rbx
    dec %ecx
    jnz next
  `, [0x70008,0x170008], 23, 101);
  assert.equal(r.context.gpr[3],16000n * 10n + 8000n * 16001n);
  assert.deepEqual(r.words,[10n,1n]);
});

test('taken edges keep the final transfer, status and grant cuts in instruction order', async () => {
  // The output of the first load becomes the input of the next lap.
  // A change of page must be resolved at the actual operand.
  const r = await runWords(`
    mov $512,%ecx
    xor %ebx,%ebx
  outer:
    mov $0x70f04,%esi
    lea 4(%rsi),%rdi
    mov %ecx,(%rsi)
    mov $2,%edx
    mov $135,%r9d
    cmp $129,%ecx
    cmovb %r9d,%edx
    stc
  copy:
    mov (%rsi),%r8d
    mov %r8d,(%rdi)
    lea 4(%rsi),%rsi
    lea 4(%rdi),%rdi
    dec %edx
    jnz copy
    adc %r8d,%ebx
    dec %ecx
    jnz outer
  `, [0x70ff8,0x71000,0x71118], 43, 641);
  assert.equal(r.context.gpr[3],512n * 513n / 2n + 512n);
  assert.deepEqual(r.words,[0x100000001n,0x100000001n,0x100000001n]);
});

test('variable paths keep exact credit through nested returns and a short outer lap', async () => {
  // Both inner lengths and the number of visits depend on live input.
  // The last outer lap also reads the value stored on its predecessor.
  const r = await runWords(`
    mov $0x70000,%edi
    movq $0,(%rdi)
  outer:
    mov (%rdi),%rax
    mov %ecx,%edx
    and $3,%edx
    inc %edx
  inner:
    test $1,%dl
    jz short
    add %rdx,%rax
    add %rcx,%rax
  short:
    inc %rax
    dec %edx
    jnz inner
    mov %rax,(%rdi)
    dec %ecx
    jnz outer
  `, [0x70000], 31, 67, 127, 1021);
  let sum = 0;
  for (let i = 16000; i > 0; --i)
    for (let j = 1 + (i & 3); j > 0; --j)
      sum += 1 + ((j & 1) ? i + j : 0);
  assert.deepEqual(r.words, [BigInt(sum)]);
});

test('alternate entries preserve a transparent loop header and exact short grants', async () => {
  const result = await runWords(`
    mov $0x70000,%edi
    mov $1500,%ecx
    movq $0,(%rdi)
    mov $-13,%r8d
  head:
    movslq %r8d,%rax
  body:
    mov (%rdi),%rbx
    add %rax,%rbx
    mov %rbx,(%rdi)
    add $1,%r8d
    jnz head
    mov $-13,%r8d
    mov $5,%eax
    dec %ecx
    jnz body
  `, [0x70000], 19, 43, 157, 521);
  // Initial visit includes -13. Later visits replace -13 with +5.
  assert.deepEqual(result.words, [BigInt.asUintN(64, -91n - 1499n * 73n)]);
});

test('a grant for one unwatched word cannot cover later stores in a copy', async () => {
  // Reading the alias watches 0x3018. The first pair can write 0x3010.
  // The next pair changes the translation used immediately after the loop.
  const result = await runWords(`
    movl $11,0x70000
    movl $31,0x270000
    movq $0x87,0x3018
    mov $0x200087,%edx
    xor %ebx,%ebx
    mov $4096,%ecx
  outer:
    mov 0x670000,%eax
    mov %rdx,0x71008
    mov $0x71000,%esi
    mov $0x3010,%edi
    mov $8,%r10d
  copy:
    mov (%rsi),%rax
    mov %rax,(%rdi)
    lea 8(%rsi),%rsi
    lea 8(%rdi),%rdi
    dec %r10d
    jnz copy
    mov 0x670000,%eax
    add %rax,%rbx
    xor $0x200000,%edx
    dec %ecx
    jnz outer
  `, [0x3010,0x3018,0x3020], 41, 1019);
  assert.equal(result.context.gpr[3], 2048n * 42n);
  assert.deepEqual(result.words, [0n,0xa7n,0n]);
});

test('a first copy funds the same lap on fresh, dirty and partially written pages', async () => {
  const r = await runWords(`
    mov $0x180000,%r11d
    mov $4096,%ecx
    movabs $0x8123456789abcdef,%rax
    mov %rax,0x72008
    mov %rax,0x72ff0
    movq $-1,0x1a0000
  outer:
    mov $0x72008,%esi
    mov $0x17f000,%edi
    mov $2,%edx
    mov $255,%r10d
    cmp $64,%ecx
    cmovbe %r10d,%edx
    cmovbe %r11d,%edi
  copy:
    mov (%rsi),%r8
    mov 8(%rsi),%r9
    lea 16(%rsi),%rsi
    mov %r8,(%rdi)
    mov %r9,8(%rdi)
    lea 16(%rdi),%rdi
    dec %edx
    jnz copy
    lea 16(%rdi),%r10
    cmp $64,%ecx
    cmovbe %r10d,%r11d
    dec %ecx
    jnz outer
  `, [0x180000,0x1a0000,0x1bf000,0x1bffe0,0x1bffe8,0x1bfff0], 19, 263, 4093);
  const v = 0x8123456789abcdefn;
  assert.deepEqual(r.words, [v,v,v,0n,v,0n]);
  assert.deepEqual(r.context.gpr.slice(8,10), [0n,v]);
});

test('a descending group restores signed and partial lanes across a page cut', async () => {
  const result = await runWords(`
    mov $384,%ecx
    movabs $0x50acdaefcafe4567,%r9
  outer:
    mov $0x71100,%esi
    lea -4(%rsi),%rdi
    movl $0xff008127,-2(%rsi)
    mov $137,%edx
    stc
  next:
    movswq (%rsi),%r8
    mov %r8w,(%rdi)
    lea -4(%rsi),%rsi
    mov 2(%rsi),%r9w
    mov %r9w,-2(%rdi)
    lea -4(%rdi),%rdi
    dec %edx
    jnz next
    adc $0,%ebx
    dec %ecx
    jnz outer
  `, [0x70f00,0x70ffc,0x71000], 43, 641);
  assert.equal(result.context.gpr[8], 0xffffffffffffff00n);
  assert.equal(result.context.gpr[9], 0x50acdaefcafe8127n);
  assert.equal(result.context.gpr[3], 384n);
  assert.deepEqual(result.words, Array(3).fill(0x8127ff008127ff00n));
});

test('rootfs automatically restores RAM and request pages after success or a work cut', async () => {
  const image = vmlinux();
  const code = [
    0xc7,0x04,0x25,8,0x30,0,0,0x83,0,0,0x80, // map VA 2 MiB to the I/O reservation
    0xbf,0,0,0x20,0,                         // edi = control
    0xba,2,5,0,0, 0xb0,1, 0xee,               // ready
    0xfe,0x04,0x25,0,0,0x11,0,               // increment an ordinary RAM byte
    0x8a,0x87,0,0x10,0,0,                    // al = stdin[0]
    0x88,0x87,0,0x20,0,0,                    // stdout[0] = al
    0x8a,0x04,0x25,0,0,0x11,0,               // al = RAM byte
    0x88,0x87,1,0x20,0,0,                    // stdout[1] = al
    0xc6,0x47,48,2, 0xc6,0x47,16,1,           // length and status
    0xba,1,5,0,0, 0xb0,1, 0xee, 0xf4,         // done
  ];
  image.writeBigUInt64LE(BigInt(code.length), 96);
  image.set(code, 0x100);
  const layers = [new Uint8Array(4096), new Uint8Array(4096)];
  layers[1]![3] = 71;
  const options = {image, ramBytes, rootfs: layers};
  await assert.rejects(startMachine(module, {...options, bootUnits: 1n}), /work limit/);
  const vm = await startMachine(module, options);
  try {
    assert.equal(vm.physical8(0x40001003n), 71);
    await assert.rejects(vm.runBatch(['cat'], new Uint8Array(4097)), RangeError);
    for (const [i, input] of [33, 42, 0].entries()) {
      if (i === 2) await assert.rejects(vm.runBatch(['cat'], Uint8Array.of(55), 2n), /work limit/);
      const running = vm.runBatch(['cat'], input ? Uint8Array.of(input) : undefined);
      await assert.rejects(vm.runBatch(['cat']), /already running/);
      const r = await running;
      assert.deepEqual([...r.stdout], [input, 1]);
      assert.equal(r.exit, 0);
      assert.equal(r.restoredPages === 0, i === 0);
    }
  } finally { vm.discard(); }
});

test('a hot call across a 2 MiB boundary survives remap, callee rewrite and caller rewrite', async () => {
  for (const [change, expected] of [
    ['movq $0x83,0x3008; invlpg (0x270000)', 0n],
    ['movb $0xcb,0x270001', 0n],
    ['movl $2,again+1', 1800000n],
  ] as const) {
    // Prewarm a separate callee. Its two placements count in opposite
    // directions. The last case changes the root's iteration count.
    const image = longMode(`
      mov $0x90000,%esp
      movabs $0xc3fa75caffc3ff,%rax
      mov %rax,0x270000
      movabs $0xc3fa75caffcbff,%rax
      mov %rax,0x70000
      mov $24000,%edx
      call 0x270000
      xor %ebx,%ebx
      mov $2,%esi
    phase:
      mov $600000,%ecx
    again:
      mov $1,%edx
      call 0x270000
      dec %ecx
      jnz again
      dec %esi
      jz done
      mov %ebx,0x80000
      ${change}
      jmp phase
    done:
      hlt
    `);
    const cpu = await startMachine(module, {image, ramBytes});
    try {
      for (;;) {
        const stop = cpu.run(150000);
        if (stop.code === STOP.compile) assert(await cpu.compilePending());
        else if (stop.code !== STOP.budget) {
          assert.equal(stop.code, STOP.halt);
          break;
        }
        assert(cpu.work().units < 16000000n);
      }
      const first = Buffer.from(Array.from({length: 4}, (_, i) => cpu.physical8(0x80000n + BigInt(i))));
      assert.equal(first.readUInt32LE(), 600000);
      assert.equal(cpu.context().gpr[3], expected, change);
      assert(cpu.work().compiledRetired > 8000000n);
    } finally { cpu.discard(); }
  }
});

test('CR0 keeps generated code from the x87 unit', async () => {
  for (const scalar of [false, true]) {
    const cpu = await startMachine(module, {image: longMode(`
      mov $0x80000,%edi
      mov $4000,%ebx
    outer: mov %cr0,%rax
      xor %edx,%edx
      cmp $1,%ebx
      sete %dl
      shl $3,%edx
      or %rdx,%rax
      mov %rax,%cr0
      mov $8,%ecx
    inner: mov %rcx,(%rdi)
    load: fildq (%rdi)
      fiaddl (%rdi)
      fistpq 8(%rdi)
      dec %ecx
      jnz inner
      dec %ebx
      jnz outer
      hlt
    `), ramBytes});
    try {
      let stop = cpu.run(1 << 16);
      while (stop.code === STOP.compile || stop.code === STOP.budget) {
        if (stop.code === STOP.compile) assert(scalar || await cpu.compilePending());
        stop = cpu.run(1 << 16);
      }
      // The last outer lap sets TS, and its first load stops.
      assert.equal(stop.code, 3);
      const {gpr} = cpu.context(), {retired, compiledRetired} = cpu.work();
      assert.deepEqual([gpr[1], gpr[3], gpr[0]! & 8n], [8n, 1n, 8n]);
      assert.equal(cpu.physical8(0x80008n), 2);
      assert.equal(scalar ? 0n : 1n, compiledRetired > retired / 2n ? 1n : 0n);
    } finally { cpu.discard(); }
  }
});
