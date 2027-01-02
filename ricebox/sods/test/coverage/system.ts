// Operating-system patterns on the common fastest path. Each case runs a
// kernel-mode loop on the bare board at two sizes. The runner compares the
// compiled run with the scalar run, then reports the marginal cost of a
// lap and every host transition a lap still takes: an owner effect, a
// region target lookup, a slow read, a stack transfer, or an instruction
// retired outside generated code. A case with none of them stays on the
// fastest path; any other entry names where it falls off.
//   SODS_WASM=compiler.wasm node test/coverage/system.ts [filter]
import assert from 'node:assert/strict';
import {performance} from 'node:perf_hooks';
import {startMachine} from '../../src/sdk/index.ts';
import {STOP} from '../../src/sdk/engine.ts';
import {module} from '../runtime/support.ts';
import {longMode, ramBytes} from '../runtime/long-mode.ts';

// Count calls from generated code into the owner. Only machines started
// while counting see the wrapped imports; timed runs call the exports.
const calls = {target: 0, effect: 0, read: 0, stack: 0};
let counting = false;
const Native = WebAssembly.Instance;
WebAssembly.Instance = function (m: WebAssembly.Module, imports?: WebAssembly.Imports) {
  const engine = imports?.engine as Record<string, unknown> | undefined;
  if (counting && engine && typeof engine.target === 'function') {
    const wrapped: Record<string, unknown> = {...engine};
    for (const k of Object.keys(calls) as (keyof typeof calls)[]) {
      const f = engine[k];
      if (typeof f === 'function') wrapped[k] = (...a: unknown[]) => { calls[k]++; return f(...a); };
    }
    imports = {...imports, engine: wrapped as WebAssembly.ModuleImports};
  }
  return new Native(m, imports);
} as unknown as typeof WebAssembly.Instance;
WebAssembly.Instance.prototype = Native.prototype;

// `shift` divides both sizes by a power of two for laps that make many calls.
type Case = {area: string; name: string; setup?: string; body: string; after?: string; shift?: number; grant?: number};
const data = 0x70000;
// Every loop counts down %r12 with %rdi at a data page and a valid stack.
const loop = (c: Case, n: number) => `
    mov $0x90000,%rsp
    mov $${data},%edi
    ${c.setup ?? ''}
    mov $${n},%r12
  lap:
    ${c.body}
    dec %r12
    jnz lap
    hlt
    ${c.after ?? ''}`;

const f1 = 'f1: add $1,%rax\n ret';
// Every start needs 4,096 arrivals before it is compiled. Both sizes
// first make that many calls, so the difference is the steady state.
const warm = 'mov $4200,%r13\n warm: call all\n dec %r13\n jnz warm';
// A typical small kernel function: a frame, two saved registers, a load,
// a compare and branch, an update of memory and a returned status.
const kernelFunction = (i: number) => `g${i}: push %rbp
    mov %rsp,%rbp
    push %rbx
    push %r12
    mov ${8 * (i % 64)}(%rdi),%rbx
    lea 1(%rbx),%r12
    cmp $${i},%rbx
    jb 1f
    addq $1,${8 * (i % 64)}(%rdi)
  1:
    mov %r12,%rax
    and $7,%eax
    pop %r12
    pop %rbx
    pop %rbp
    ret`;
// Make the code at a site hot before the lap's own loop is compiled.
const early = (site: string) => `mov $5000,%r13\n 3: ${site}\n dec %r13\n jnz 3b`;
// Distinct bytes in the data page, then a REP that restores %rdi.
const bytes = 'xor %ecx,%ecx\n 2: mov %cl,(%rdi,%rcx)\n mov %ch,1024(%rdi,%rcx)\n inc %ecx\n cmp $2048,%ecx\n jb 2b';
const string = (setup: string, op: string) => `mov %rdi,%r9\n ${setup}\n rep ${op}\n mov %r9,%rdi`;
const cases: Case[] = [
  {area: 'control', name: 'register body', body: 'add %r12,%rax\n xor $5,%rbx'},
  {area: 'control', name: 'memory update', body: 'add %r12,(%rdi)'},
  {area: 'control', name: 'push and pop', body: 'push %r12\n pop %rbx'},
  {area: 'calls', name: 'direct call', body: 'call f1', after: f1},
  {area: 'calls', name: 'call chain of three', body: 'call c1',
    after: 'c1: call c2\n ret\n c2: call c3\n ret\n c3: add $1,%rax\n ret'},
  {area: 'calls', name: 'indirect call in register', setup: 'lea f1(%rip),%r8', body: 'call *%r8', after: f1},
  {area: 'calls', name: 'indirect call in memory', setup: 'lea f1(%rip),%rax\n mov %rax,8(%rdi)',
    body: 'call *8(%rdi)', after: f1},
  {area: 'calls', name: 'jump in register', setup: 'lea joined(%rip),%r8', body: 'jmp *%r8\n joined:'},
  // A kernel switch: the table jump sits in a called function.
  {area: 'calls', name: 'jump table', body: 'mov %r12,%rax\n and $3,%eax\n call switch',
    after: 'switch: jmp *table(,%rax,8)\n j0: add $1,%rbx\n ret\n j1: add $2,%rbx\n ret\n' +
      'j2: add $3,%rbx\n ret\n j3: add $4,%rbx\n ret\n .p2align 3\n table: .quad j0, j1, j2, j3'},
  {area: 'calls', name: 'function with saved registers', body: 'call saved',
    after: 'saved: push %rbp\n mov %rsp,%rbp\n push %rbx\n push %r12\n mov %rdi,%rbx\n addq $1,(%rbx)\n' +
      ' pop %r12\n pop %rbx\n pop %rbp\n ret'},
  {area: 'calls', name: 'returned value tested', body: 'call zero\n test %eax,%eax\n jne skip\n add $1,%rbx\n skip:',
    after: 'zero: xor %eax,%eax\n ret'},
  {area: 'calls', name: 'call to another page', body: 'call far', after: '.balign 4096\n far: add $1,%rax\n ret'},
  {area: 'calls', name: 'stack frame locals', body: 'call locals',
    after: 'locals: sub $24,%rsp\n mov %r12,8(%rsp)\n mov 8(%rsp),%rax\n add %rax,16(%rsp)\n add $24,%rsp\n ret'},
  // Kernel paths run thousands of distinct functions a few times each, so
  // their cost includes the size of the generated code. The same body in
  // one function and in 256 copies shows what the footprint adds.
  {area: 'footprint', name: 'one function called 256 times', shift: 6, setup: warm,
    body: 'call all', after: 'all: ' + Array.from({length: 256}, () => 'call g0').join('\n') + '\n ret\n' + kernelFunction(0)},
  {area: 'footprint', name: '256 distinct functions', shift: 6, setup: warm,
    body: 'call all', after: 'all: ' + Array.from({length: 256}, (_, i) => `call g${i}`).join('\n') + '\n ret\n' +
      Array.from({length: 256}, (_, i) => kernelFunction(i)).join('\n')},
  // The callee is compiled first, from another site, so the lap reaches
  // it across a region boundary, as kernel code reaches shared helpers.
  {area: 'boundaries', name: 'call to a compiled function', setup: early('call pf'),
    body: 'call pf', after: 'pf: add $1,%rax\n ret'},
  {area: 'boundaries', name: 'jump to a compiled block', setup: early('lea 2f(%rip),%r9\n jmp pj\n 2:'),
    body: 'lea 1f(%rip),%r9\n jmp pj\n 1:', after: 'pj: add $1,%rax\n jmp *%r9'},
  {area: 'boundaries', name: 'call to a compiled kernel function', setup: early('call g1'),
    body: 'call g1', after: kernelFunction(1)},
  // A suspended caller waits on the native stack for one return address.
  // These callees leave another way, or come back somewhere else.
  {area: 'returns', name: 'inlined callee ends in a compiled block', setup: early('call pt'),
    body: 'call ph\n add %rax,%rbx', after: 'pt: add $1,%rax\n ret\n ph: add $3,%rbx\n test $1,%r12b\n jne pt\n jmp pt'},
  {area: 'returns', name: 'callee that drops its return address', setup: early('call pf'),
    body: 'lea 1f(%rip),%r9\n call drop\n add $7,%rbx\n 1: call pf', after: 'pf: add $1,%rax\n ret\n drop: add $8,%rsp\n jmp *%r9'},
  {area: 'returns', name: 'callee that returns past its call', setup: early('call past\n add $7,%rbx'),
    body: 'call past\n add $7,%rbx\n add $1,%rcx', after: 'past: testb $1,%r12b\n je 1f\n addq $4,(%rsp)\n 1: ret'},
  {area: 'returns', name: 'recursion of 40 levels', shift: 3, setup: 'mov $300,%r13\n 3: mov $40,%ecx\n call deep\n dec %r13\n jnz 3b',
    body: 'mov $40,%ecx\n call deep', after: 'deep: push %rbx\n add %rcx,%rax\n dec %ecx\n jz 1f\n call deep\n 1: pop %rbx\n add $1,%rbx\n ret'},
  {area: 'floating point', name: 'x87 load, add and store', body: 'mov %r12,(%rdi)\n fildq (%rdi)\n fiaddl 8(%rdi)\n fistpq 16(%rdi)'},
  {area: 'floating point', name: 'convert and compare a double', body: 'cvtsi2sd %r12,%xmm1\n comisd %xmm0,%xmm1\n adc $0,%rbx'},
  // The data page has never been written, so it has no backing yet.
  {area: 'paging', name: 'load from a page never written', body: 'mov 8(%rdi),%rbx\n add %rbx,%rax'},
  {area: 'paging', name: 'load from a written page', setup: 'movq $3,8(%rdi)', body: 'mov 8(%rdi),%rbx\n add %rbx,%rax'},
  {area: 'paging', name: 'load from a page first written on the way', body: 'cmp $2048,%r12\n jne 1f\n movq $3,0xa0008\n 1: mov 0xa0008,%rbx\n add %rbx,%rax'},
  {area: 'interrupts', name: 'cli and sti', body: 'cli\n add $1,%rax\n sti'},
  {area: 'interrupts', name: 'pushf, cli, popf', body: 'pushfq\n cli\n add $1,%rax\n popfq'},
  {area: 'interrupts', name: 'irq save and restore', body: 'pushfq\n pop %rax\n cli\n add $1,%rbx\n push %rax\n popfq'},
  {area: 'interrupts', name: 'popf restores arithmetic flags', body: 'cmp $5,%r12\n pushfq\n xor %eax,%eax\n popfq\n adc $0,%rbx'},
  {area: 'interrupts', name: 'popf with interrupts still masked', body: 'pushfq\n cli\n pushfq\n popfq\n add $1,%rbx\n popfq'},
  {area: 'interrupts', name: 'iretq to the same ring', body: 'mov %rsp,%rax\n push $0x18\n push %rax\n pushfq\n' +
    'push $0x10\n lea 1f(%rip),%rax\n push %rax\n iretq\n 1:'},
  {area: 'atomics', name: 'lock xadd', body: 'mov $1,%ebx\n lock xadd %rbx,(%rdi)'},
  {area: 'atomics', name: 'lock cmpxchg and release', body: 'xor %eax,%eax\n mov $1,%edx\n' +
    'lock cmpxchg %edx,16(%rdi)\n movl $0,16(%rdi)'},
  {area: 'atomics', name: 'xchg with memory', body: 'xchg %rax,24(%rdi)'},
  {area: 'atomics', name: 'lock bts and btr', body: 'lock btsq $3,32(%rdi)\n lock btrq $3,32(%rdi)'},
  {area: 'per-cpu', name: 'gs-relative access', setup: 'mov $0xc0000101,%ecx\n mov $0x70000,%eax\n xor %edx,%edx\n wrmsr',
    body: 'mov %gs:40,%rax\n incq %gs:48'},
  {area: 'per-cpu', name: 'swapgs pair', body: 'swapgs\n swapgs'},
  {area: 'strings', name: 'rep stosq 64 bytes', body: 'mov %rdi,%r9\n lea 256(%r9),%rdi\n mov $8,%ecx\n' +
    'xor %eax,%eax\n rep stosq\n mov %r9,%rdi'},
  {area: 'strings', name: 'rep movsq 64 bytes', body: 'mov %rdi,%r9\n lea 512(%r9),%rdi\n lea 1024(%r9),%rsi\n' +
    'mov $8,%ecx\n rep movsq\n mov %r9,%rdi'},
  {area: 'strings', name: 'clear one page', body: 'mov %rdi,%r9\n mov $0x71000,%edi\n mov $512,%ecx\n' +
    'xor %eax,%eax\n rep stosq\n mov %r9,%rdi'},
  // Lengths and overlaps at the edges of the shared string function. The
  // data page starts with distinct bytes, so a wrong order would show.
  {area: 'strings', name: 'rep stosb of 0 to 63 bytes', setup: bytes, body: string('lea 101(%r9),%rdi\n mov %r12d,%ecx\n and $63,%ecx\n mov %r12d,%eax', 'stosb')},
  {area: 'strings', name: 'rep stosw of 0 to 31 words', setup: bytes, body: string('lea 200(%r9),%rdi\n mov %r12d,%ecx\n and $31,%ecx\n mov $0x10203,%eax', 'stosw')},
  {area: 'strings', name: 'rep stosl of a pattern', setup: bytes, body: string('lea 300(%r9),%rdi\n mov $99,%ecx\n mov $0x1020304,%eax', 'stosl')},
  {area: 'strings', name: 'rep movsb of 0 to 63 bytes', setup: bytes, body: string('lea 401(%r9),%rdi\n lea 1027(%r9),%rsi\n mov %r12d,%ecx\n and $63,%ecx', 'movsb')},
  {area: 'strings', name: 'rep movsb down over itself', setup: bytes, body: string('lea 500(%r9),%rdi\n lea 503(%r9),%rsi\n mov $90,%ecx', 'movsb')},
  {area: 'strings', name: 'rep movsb of 1000 down over itself', setup: bytes, body: string('lea 500(%r9),%rdi\n lea 503(%r9),%rsi\n mov $1000,%ecx', 'movsb')},
  {area: 'strings', name: 'rep movsb repeating a prefix', setup: bytes, body: string('lea 703(%r9),%rdi\n lea 700(%r9),%rsi\n mov $90,%ecx', 'movsb')},
  {area: 'strings', name: 'rep movsb backward', setup: bytes, body: string('std\n lea 900(%r9),%rdi\n lea 890(%r9),%rsi\n mov $40,%ecx', 'movsb') + '\n cld'},
  {area: 'strings', name: 'rep movsq with a 3-byte gap', setup: bytes, body: string('mov %r12,700(%r9)\n lea 703(%r9),%rdi\n lea 700(%r9),%rsi\n mov $11,%ecx', 'movsq')},
  {area: 'strings', name: 'rep stosb with short grants', grant: 47, body: string('lea 420(%r9),%rdi\n mov $64,%ecx\n mov %r12d,%eax', 'stosb')},
  {area: 'strings', name: 'rep movsb from across a page', setup: bytes, body: string('lea 100(%r9),%rdi\n lea 4090(%r9),%rsi\n mov $20,%ecx\n mov %r12,%rax', 'movsb') + '\n add 100(%rdi),%rbx'},
  {area: 'strings', name: 'rep stosq across a page', setup: bytes, body: string('lea 4072(%r9),%rdi\n mov $6,%ecx\n mov %r12,%rax', 'stosq') + '\n mov 4112(%rdi),%rbx'},
  // One element without REP, as musl aligns and ends a copy.
  {area: 'strings', name: 'movsb', body: 'lea 256(%rdi),%rsi\n mov %rdi,%r9\n movsb\n mov %r9,%rdi'},
  {area: 'strings', name: 'movsq backward', body: 'lea 256(%rdi),%rsi\n mov %rdi,%r9\n std\n movsq\n cld\n mov %r9,%rdi'},
  {area: 'strings', name: 'lodsb and stosb', body: 'lea 256(%rdi),%rsi\n mov %rdi,%r9\n lodsb\n add %r12,%rax\n stosb\n mov %r9,%rdi'},
  {area: 'strings', name: 'cmpsb and scasb', body: 'lea 256(%rdi),%rsi\n mov %rdi,%r9\n cmpsb\n adc $0,%rbx\n scasb\n adc $0,%rbx\n mov %r9,%rdi'},
  {area: 'strings', name: 'rep movsb of a page', body: 'mov %rdi,%r9\n mov $0x71000,%edi\n mov $0x72000,%esi\n mov $4096,%ecx\n' +
    ' rep movsb\n mov %r9,%rdi'},
  {area: 'strings', name: 'mark bytes in a lookup table', setup: bytes, body:
    'lea 224(%rdi),%rsi\n lea 512(%rdi),%rdx\n 1: movzbl (%rsi),%ecx\n add $1,%rsi\n' +
    ' movb $1,(%rdx,%rcx)\n test %cl,%cl\n jne 1b\n add %rsi,%rbx'},
  {area: 'strings', name: 'SSE2 interleaved halves', setup: bytes, body:
    'movlpd (%rdi),%xmm1\n movlpd 64(%rdi),%xmm2\n movhpd 8(%rdi),%xmm1\n movhpd 72(%rdi),%xmm2\n' +
    ' pcmpeqb %xmm2,%xmm1\n pmovmskb %xmm1,%edx\n add %edx,%ebx'},
  {area: 'strings', name: 'SSE2 clear 256 bytes', setup: bytes, body: 'pxor %xmm0,%xmm0\n' +
    Array.from({length: 16}, (_, i) => `movaps %xmm0,${16 * i}(%rdi)`).join('\n')},
  {area: 'strings', name: 'SSE2 half loads and stores', setup: bytes, body:
    'mov %r12,3(%rdi)\n movlps 3(%rdi),%xmm2\n movhps 17(%rdi),%xmm2\n' +
    ' movhps %xmm2,40(%rdi)\n movlps %xmm2,48(%rdi)'},
  {area: 'strings', name: 'SSE2 split half loads and stores', setup: bytes, body:
    'movq %r12,%xmm2\n movlps %xmm2,4093(%rdi)\n movhps 4093(%rdi),%xmm2\n movhps %xmm2,40(%rdi)'},
  // The loader compares symbol names with SSE2: aligned 16-byte loads,
  // byte compares, a byte shift to realign, and a mask of the result.
  {area: 'strings', name: 'SSE2 compare of 16 bytes', body:
    'movdqa (%rdi),%xmm2\n movdqa 16(%rdi),%xmm1\n pxor %xmm0,%xmm0\n movdqa %xmm2,%xmm4\n' +
    ' psrldq $11,%xmm3\n pslldq $5,%xmm2\n por %xmm3,%xmm2\n pcmpeqb %xmm1,%xmm0\n' +
    ' pcmpeqb %xmm2,%xmm1\n psubb %xmm0,%xmm1\n pmovmskb %xmm1,%edx\n sub $0xffff,%edx\n' +
    ' movdqa %xmm4,%xmm3\n add %rdx,%rbx'},
  {area: 'paging', name: 'page-table entry write', body: 'mov %r12,%rax\n and $1,%eax\n shl $21,%rax\n' +
    'or $0x400087,%rax\n mov %rax,0x3020'},
  {area: 'paging', name: 'invlpg', body: 'invlpg (%rdi)'},
  {area: 'paging', name: 'cr3 reload', body: 'mov %cr3,%rax\n mov %rax,%cr3'},
  {area: 'system', name: 'rdtsc', body: 'rdtsc'},
  {area: 'system', name: 'pause', body: 'pause'},
];

async function run(c: Case, n: number, {compare = false, scalar = false} = {}) {
  const cpu = await startMachine(module, {image: longMode(loop(c, n)), ramBytes});
  try {
    const t = performance.now();
    for (;;) {
      const stop = cpu.run(c.grant ?? (1 << 20));
      // The scalar run leaves every offer unanswered.
      if (stop.code === STOP.compile) assert(scalar || await cpu.compilePending());
      else if (stop.code !== STOP.budget) {
        assert.equal(stop.code, STOP.halt, `${c.name}: stop at 0x${stop.pc.toString(16)}`);
        break;
      }
    }
    const ms = performance.now() - t;
    const w = cpu.work(), ctx = cpu.context();
    // The data page, the two after it, and the page first written late.
    const page = compare ? Buffer.from(Array.from({length: 4 * 4096}, (_, i) =>
      cpu.physical8(BigInt(i < 3 * 4096 ? data + i : 0xa0000 + i - 3 * 4096)))) : Buffer.alloc(0);
    return {ms, retired: w.retired, compiled: w.compiledRetired, scalar: w.retired - w.compiledRetired, ctx, page, bytes: Number(w.regionBytes), emitted: Number(w.emittedInstructions)};
  } finally { cpu.discard(); }
}

// The footprint cases keep compiling for their first thousand laps, so a
// difference between two sizes mostly measures that. Run one machine
// until nothing compiles, then time whole grants: the best one has the
// least interference. The falls are counted over the same grants.
async function steady(c: Case) {
  const cpu = await startMachine(module, {image: longMode(loop(c, 2 ** 31 - 1)), ramBytes});
  const grant = async () => {
    for (let ms = 0; ;) {
      const t = performance.now(), stop = cpu.run(1 << 20);
      ms += performance.now() - t;
      if (stop.code !== STOP.compile) { assert.equal(stop.code, STOP.budget); return ms; }
      await cpu.compilePending();
    }
  };
  // V8 needs idle turns to install its optimized code.
  const grants = async (n: number) => {
    let best = Infinity;
    for (let i = 0; i < n; i++) {
      const before = cpu.work().retired, ms = await grant();
      best = Math.min(best, ms * 1e6 / Number(cpu.work().retired - before));
      if (i % 8 === 0) await new Promise(done => setTimeout(done, 1));
    }
    return best;
  };
  await grants(700);
  for (const k of Object.keys(calls) as (keyof typeof calls)[]) calls[k] = 0;
  const start = cpu.work(), best = await grants(300), end = cpu.work();
  const retired = Number(end.retired - start.retired);
  const result = {ns: best, retired, falls: {...calls, scalar: retired - Number(end.compiledRetired - start.compiledRetired)}};
  cpu.discard();
  return result;
}

const filter = process.argv[2] ?? '';
// Wide sizes and the best of five keep tier-up and compile time out of
// the marginal cost; transitions are counted at the narrower pair.
const [small, large] = [1 << 14, 1 << 20];
let failed = 0;
for (const c of cases) {
  const label = `${c.area}: ${c.name}`;
  if (!label.includes(filter)) continue;
  // The compiled and scalar runs must agree on every register and byte.
  // The size has to pass the 4,096 arrivals that start a compilation, or
  // the comparison would only see the interpreter twice.
  const laps = (1 << 13) >> (c.shift ?? 0);
  const [fast, slow] = [await run(c, laps, {compare: true}), await run(c, laps, {compare: true, scalar: true})];
  assert(fast.compiled > 0n && slow.compiled === 0n, `${c.name}: compiled ${fast.compiled}, scalar run compiled ${slow.compiled}`);
  const exact = fast.page.equals(slow.page) && fast.ctx.pc === slow.ctx.pc
    && fast.ctx.rflags === slow.ctx.rflags && fast.ctx.gpr.every((v, i) => v === slow.ctx.gpr[i]);
  if (!exact) failed++;
  let code = {bytes: 0, emitted: 0};
  const best = async (n: number) => {
    let ms = Infinity;
    for (let r = 0; r < 5; r++) {
      const result = await run(c, n);
      ms = Math.min(ms, result.ms);
      code = result;
    }
    return ms;
  };
  if (c.area === 'footprint') {
    // A lap is 256 calls of 17 instructions and one CALL each, and its loop.
    const lap = 256 * 18 + 4, {ns} = await steady(c);
    counting = true;
    const {falls, retired} = await steady(c);
    counting = false;
    code = await run(c, laps);
    console.log(`${label.padEnd(42)} ${exact ? 'exact   ' : 'MISMATCH'} ${(ns * lap).toFixed(1).padStart(8)} ns/lap ` +
      `${(code.bytes / code.emitted).toFixed(0).padStart(5)} B/ins  ${(ns * lap / 256).toFixed(1)} ns/call, falls: ` +
      Object.entries(falls).map(([k, v]) => `${k} ${(v * lap / retired).toFixed(2)}`).join(', '));
    continue;
  }
  const k = c.shift ?? 0;
  const ns = ((await best(large >> k)) - (await best(small >> k))) * 1e6 / ((large - small) >> k);
  // Generated Wasm bytes per emitted guest instruction, a deterministic
  // measure of the code a cold path has to load.
  const size = code.emitted ? (code.bytes / code.emitted).toFixed(0) : '-';
  // Host transitions per lap, from the difference between two sizes.
  counting = true;
  const per = async (n: number) => {
    for (const k of Object.keys(calls) as (keyof typeof calls)[]) calls[k] = 0;
    const r = await run(c, n);
    return {...calls, scalar: Number(r.scalar)};
  };
  const [a, b] = [await per((1 << 12) >> k), await per((1 << 17) >> k)];
  counting = false;
  const lap = Object.fromEntries(Object.keys(a).map(key =>
    [key, ((b as Record<string, number>)[key]! - (a as Record<string, number>)[key]!) / (((1 << 17) - (1 << 12)) >> k)]));
  const falls = Object.entries(lap).filter(([, v]) => v >= 0.01).map(([k, v]) => `${k} ${v.toFixed(2)}`);
  console.log(`${label.padEnd(42)} ${exact ? 'exact   ' : 'MISMATCH'} ${ns.toFixed(1).padStart(8)} ns/lap ${size.padStart(5)} B/ins  ` +
    (falls.length ? 'falls: ' + falls.join(', ') : 'compiled'));
}
process.exitCode = failed ? 1 : 0;
