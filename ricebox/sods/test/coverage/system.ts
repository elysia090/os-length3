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

type Case = {area: string; name: string; setup?: string; body: string; after?: string};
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
  {area: 'interrupts', name: 'cli and sti', body: 'cli\n add $1,%rax\n sti'},
  {area: 'interrupts', name: 'pushf, cli, popf', body: 'pushfq\n cli\n add $1,%rax\n popfq'},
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

async function run(c: Case, n: number, grant: number) {
  const cpu = await startMachine(module, {image: longMode(loop(c, n)), ramBytes});
  try {
    const t = performance.now();
    for (;;) {
      const stop = cpu.run(grant);
      if (stop.code === STOP.compile) assert(await cpu.compilePending());
      else if (stop.code !== STOP.budget) {
        assert.equal(stop.code, STOP.halt, `${c.name}: stop at 0x${stop.pc.toString(16)}`);
        break;
      }
    }
    const ms = performance.now() - t;
    const w = cpu.work(), ctx = cpu.context();
    const page = Buffer.from(Array.from({length: 2048}, (_, i) => cpu.physical8(BigInt(data + i))));
    return {ms, retired: w.retired, scalar: w.retired - w.compiledRetired, ctx, page};
  } finally { cpu.discard(); }
}

const filter = process.argv[2] ?? '';
const [small, large] = [1 << 12, 1 << 17];
let failed = 0;
for (const c of cases) {
  const label = `${c.area}: ${c.name}`;
  if (!label.includes(filter)) continue;
  // The compiled and scalar runs must agree on every register and byte.
  const [fast, slow] = [await run(c, 64, 1 << 20), await run(c, 64, 1)];
  const exact = fast.page.equals(slow.page) && fast.ctx.pc === slow.ctx.pc
    && fast.ctx.rflags === slow.ctx.rflags && fast.ctx.gpr.every((v, i) => v === slow.ctx.gpr[i]);
  if (!exact) failed++;
  const best = async (n: number) => {
    let ms = Infinity;
    for (let r = 0; r < 3; r++) ms = Math.min(ms, (await run(c, n, 1 << 20)).ms);
    return ms;
  };
  const ns = ((await best(large)) - (await best(small))) * 1e6 / (large - small);
  // Host transitions per lap, from the difference between two sizes.
  counting = true;
  const per = async (n: number) => {
    for (const k of Object.keys(calls) as (keyof typeof calls)[]) calls[k] = 0;
    const r = await run(c, n, 1 << 20);
    return {...calls, scalar: Number(r.scalar)};
  };
  const [a, b] = [await per(small), await per(large)];
  counting = false;
  const lap = Object.fromEntries(Object.keys(a).map(k =>
    [k, ((b as Record<string, number>)[k]! - (a as Record<string, number>)[k]!) / (large - small)]));
  const falls = Object.entries(lap).filter(([, v]) => v >= 0.01).map(([k, v]) => `${k} ${v.toFixed(2)}`);
  console.log(`${label.padEnd(42)} ${exact ? 'exact   ' : 'MISMATCH'} ${ns.toFixed(1).padStart(8)} ns/lap  ` +
    (falls.length ? 'falls: ' + falls.join(', ') : 'compiled'));
}
process.exitCode = failed ? 1 : 0;
