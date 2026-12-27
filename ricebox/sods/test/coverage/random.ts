// Random loops against native Linux: nests, arms, cells, buffers, vectors,
// calls and moving pointers, with every register, flag and buffer compared. The
// other runners time chosen loops; this one looks for a wrong answer, with
// hot loops compiled (`open`) and without (`openDirect`).
//   SODS_WASM=compiler.wasm node test/coverage/random.ts [seed] [seconds]
// A mismatch prints its program and ends the run with status 1.
import {readFile} from 'node:fs/promises';
import {performance} from 'node:perf_hooks';
import {assemble} from '../runtime/support.ts';
import {open, openDirect, run} from '../../src/sdk/index.ts';

const name = process.argv[2] ?? '1';
let seed = Number(name) * 1000003 + 17;
const until = performance.now() + Number(process.argv[3] ?? 50) * 1000;
const rnd = (n: number) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = <T>(a: T[]) => a[rnd(a.length)]!;
const compiler = await readFile(process.env.SODS_WASM!);
const direct = await openDirect(compiler), image = await open(compiler);
type Write = (fd: number, bytes: Uint8Array) => number;
const paths: Record<string, (elf: Uint8Array, write: Write) => Promise<unknown>> = {
  direct: (elf, write) => direct(elf, write, {randomBytes: new Uint8Array(16)}),
  compiled: (elf, write) => run(image(elf), write, {randomBytes: new Uint8Array(16)}),
};

let id = 0;
const regs = ['rax', 'rbx', 'rdx', 'r9', 'r10', 'r11'];
const low: Record<string, string> = {rax: 'eax', rbx: 'ebx', rdx: 'edx', r9: 'r9d', r10: 'r10d', r11: 'r11d'};
function op(idx: string | null): string[] {
  const a = pick(regs), b = pick(regs), k = rnd(200) - 100, c = 8 * rnd(8), l = 'L' + id++;
  switch (rnd(40)) {
    case 0: case 1: return [`add $${k},%${a}`];
    case 2: return [`add %${b},%${a}`];
    case 3: return [`add %${low[b]},%${low[a]}`];
    case 4: return [`lea ${k}(%${a},%${b},2),%${a}`];
    case 5: return [`mov %${b},%${a}`];
    case 6: return [`addq $${k},${c}(%rsp)`];
    case 7: return [`mov ${c}(%rsp),%${a}`];
    case 8: return [`mov %${a},${c}(%rsp)`];
    case 9: return [`imul $${k | 1},%${a},%${a}`];
    case 10: return [`xor $${k},%${a}`];
    case 11: return ['paddq %xmm1,%xmm0'];
    case 12: return [`${pick(['paddb', 'paddw', 'paddd', 'paddq', 'psubw', 'psubq', 'pcmpgtb', 'pcmpgtw', 'pcmpgtd', 'psubusb', 'pmullw'])} %xmm0,%xmm2`];
    case 13: return idx ? [`add (%rsi,%${idx},8),%${a}`] : [`add ${c}(%rsi),%${a}`];
    case 14: return idx ? [`mov %${a},(%rdi,%${idx},8)`] : [`mov %${a},${c}(%rdi)`];
    case 15: return [`cmp $${k},%${a}`, `${pick(['jl', 'jb', 'je', 'js', 'jg', 'jne'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`];
    case 16: return [`${pick(['shr', 'shl', 'sar'])} $${1 + rnd(5)},%${a}`];
    case 17: return ['movdqu (%rsi),%xmm3', 'pxor %xmm3,%xmm2'];
    case 18: return ['movdqu %xmm0,16(%rdi)'];
    case 19: return [`and $${rnd(255)},%${low[a]}`];
    case 20: return [`addl $${k},${c}(%rsp)`];
    case 21: return [`cmpq $${k},${c}(%rsi)`, `${pick(['jl', 'jb', 'je', 'ja'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`];
    case 22: return [`cmpb $${rnd(50)},${c}(%rsp)`, `${pick(['jl', 'jb', 'je', 'ja'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`];
    case 23: case 24: return [`call ${callee()}`];
    // Updates and loads of every width, some across a page boundary.
    case 25: return [`${pick([`xorq $${k},`, `addl $${k},`, `subw $${k},`, `orb $${k},`, 'incb ', 'negl '])}`
      + (idx ? `(%rdi,%${idx},${pick([1, 2, 8])})` : `${c + rnd(8)}(%rdi)`)];
    case 26: return [`${pick(['movzbl', 'movsbl', 'movzwl', 'movswl'])} ${idx ? `${rnd(8)}(%rsi,%${idx},${pick([1, 4])})` : `${c + rnd(8)}(%rsi)`},%${low[a]}`];
    case 27: return [`${pick(['add', 'mov', 'xor'])} %${a},big+${4096 * rnd(2) + 4089 + rnd(8)}(%rip)`];
    // What the emitter has no code for: one string element in either
    // direction, some across a page, the x87 stack and scalar compares.
    case 28: case 29: {
      const w = pick(['b', 'w', 'l', 'q']), at = () => `big+${4096 * (1 + rnd(2)) + pick([8 * rnd(8), -1, -3, -8])}(%rip)`;
      const steps = Array.from({length: 1 + rnd(3)}, () => pick(['movs', 'stos', 'lods', 'cmps', 'scas']) + w);
      return ['push %rsi', 'push %rdi', `lea ${at()},%rsi`, `lea ${at()},%rdi`, `cmp $${k},%${a}`, ...(rnd(3) ? steps : ['std', ...steps, 'cld']),
        `${pick(['jl', 'jb', 'je', 'js'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`, 'sub %rdi,%rsi', `add %rsi,%${a}`, 'pop %rdi', 'pop %rsi'];
    }
    case 30: return [`fildq ${c}(%rsp)`, `fi${pick(['add', 'mul', 'subr'])}l ${8 * rnd(8)}(%rsp)`, `fistpq ${8 * rnd(8)}(%rsp)`];
    case 31: return ['fildq (%rsi)', `fildl ${c}(%rsp)`, `f${pick(['u', ''])}comip %st(1),%st`, `fstpl ${8 * rnd(8)}(%rsp)`,
      `${pick(['jb', 'je', 'jp', 'ja'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`];
    case 32: return [`cvtsi2sd %${a},%xmm4`, `movsd %xmm4,${c}(%rdi)`, `${pick(['comisd', 'ucomisd'])} ${c}(%rsi),%xmm4`,
      `${pick(['jb', 'je', 'jp', 'ja'])} ${l}`, `cvttsd2si %xmm4,%${b}`, `${l}:`];
    // Scalar doubles, among them every kind the emitted arm refuses.
    case 34: case 35: case 36: {
      const x = 4 + rnd(3), y = 4 + rnd(3), from = pick([`%xmm${y}`, `doubles+${8 * rnd(doubles.length)}(%rip)`, `${c}(%rsp)`]);
      return pick([
        [`${pick(['addsd', 'subsd', 'mulsd', 'divsd', 'minsd', 'maxsd', 'sqrtsd'])} ${from},%xmm${x}`],
        [`${pick(['addsd', 'subsd', 'mulsd', 'divsd'])} ${from},%xmm${x}`], [`movsd ${from},%xmm${x}`], [`movss ${from},%xmm${x}`],
        [`cvtsi2sd${pick([`l %${low[a]}`, `q %${a}`, `l ${c}(%rsp)`, `q ${c}(%rsp)`])},%xmm${x}`], [`cvttsd2si ${from},%${pick([a, low[a]!])}`],
        [`${pick(['comisd', 'ucomisd'])} ${from},%xmm${x}`, `${pick(['jb', 'je', 'jp', 'ja'])} ${l}`, `add $${rnd(9)},%${b}`, `${l}:`],
        [`addss ${from},%xmm${x}`], [`movsd %xmm${x},${c}(%rdi)`],
      ]);
    }
    // The x87 stack, exact and rounded, with all it says about both.
    case 37: case 38: {
      const from = () => pick([`doubles+${8 * rnd(doubles.length)}(%rip)`, `${8 * rnd(8)}(%rsi)`, `${8 * rnd(8)}(%rsp)`]);
      const push = () => `${pick(['fildq', 'fildq', 'fildl', 'filds', 'fldl', 'fldl', 'flds'])} ${from()}`;
      const word = ['0x37f', '0x37f', '0x27f', '0x77f', '0xb7f', '0xf7f'][rnd(6)]!, set = (w: string) => [`movw $${w},(%rsp)`, 'fldcw (%rsp)'];
      const lines = [push()];
      let depth = 1;
      for (let n = 1 + rnd(5); n--;) {
        if (depth < 3) { lines.push(push()); depth++; }
        const i = rnd(depth), name = pick(['add', 'mul', 'sub', 'subr', 'mul']);
        const form = rnd(5);
        if (form === 0) lines.push(`fi${name}${pick(['l', 's'])} ${from()}`);
        else if (form === 1) lines.push(`f${name} %st(${i}),%st`);
        else if (form === 2) lines.push(`f${name} %st,%st(${i})`);
        else if (form === 3 && i) { lines.push(`f${name}p %st,%st(${i})`); depth--; }
        else lines.push(`${pick(['fstl', 'fsts', 'fistl', 'fists'])} ${8 * rnd(8)}(%rdi)`);
      }
      const last = Array.from({length: depth}, () => `${pick(['fstpl', 'fstps', 'fistpq', 'fistpl', 'fistps', 'fstpt', 'fstpt', 'fisttpq', 'fisttpl', 'fisttps'])} ${8 * rnd(7)}(%rdi)`);
      return ['sub $136,%rsp', ...set(word), ...lines, 'fnstsw 64(%rdi)', ...last, 'fnstsw 66(%rdi)', ...set('0x37f'), 'fnclex', 'add $136,%rsp'];
    }
    case 33: return [pick(['stc', 'clc', `add $${k},%${a}`]), pick(['cmc', `rclq $1,${c}(%rsp)`, `rcrl $1,%${low[b]}`]), `adc $0,%${a}`];
    default: return [`push %${a}`, `pop %${b}`];
  }
}
const doubles = ['0', '0x8000000000000000', '0x3ff0000000000000', '0xbff8000000000000', '0x3fb999999999999a', '0x4059000000000000',
  '1', '0x000fffffffffffff', '0x0010000000000000', '0x8010000000000001', '0x0020000000000000', '0x7fefffffffffffff', '0x7fe0000000000001',
  '0x7ff0000000000000', '0xfff0000000000000', '0x7ff8000000000001', '0x7ff0000000000001', '0x41dfffffffc00000', '0x41e0000000000000',
  '0xc1e0000000200000', '0x43e0000000000000', '0x4340000000000001', '0x3ca0000000000000', '0x1ff0000000000003'];
// A function saves registers, may set up a frame, and works through its
// pointer arguments or copies of them.
let functions: string[] = [];
function callee(): string {
  if (functions.length > 2) return pick(functions).split(':')[0]!;
  const f = 'F' + id++, saved = regs.filter(() => rnd(3) === 0).concat(rnd(2) ? ['r8'] : []), at = 256 + 8 * rnd(8);
  const a = pick(regs), b = saved.length ? pick(saved) : a, k = rnd(200) - 100, frame = rnd(2) === 0;
  const body = Array.from({length: 1 + rnd(3)}, () => pick([
    [`mov %rdi,%${b}`, `addq $${k},${at}(%${b})`], [`mov ${at}(%rdi),%${b}`, `add %${b},%${a}`], [`addl $${k},${at}(%rdi)`],
    [`lea ${k}(%${a},%${b}),%${a}`], [`mov %${a},-24(%rsp)`, `addq $${k},-24(%rsp)`, `mov -24(%rsp),%${b}`],
  ])).flat();
  functions.push([f + ':', ...(frame ? ['push %rbp', 'mov %rsp,%rbp'] : []), ...saved.map(r => `push %${r}`), ...body,
    ...saved.toReversed().map(r => `pop %${r}`), ...(frame ? ['pop %rbp'] : []), 'ret'].join('\n'));
  return f;
}
const some = (n: number, i: string | null) => Array.from({length: n}, () => op(i)).flat();

// Additions alone, so that the loop has a closed form.
function simple(): string[] {
  const a = pick(regs), b = pick(regs), k = rnd(200) - 100;
  return pick([[`add $${k},%${a}`], [`add %rcx,%${a}`], [`add %${b},%${a}`], [`add %${low[b]},%${low[a]}`], [`lea ${k}(%${a},%rcx,4),%${a}`],
    [`lea ${k}(%rcx,%rcx,2),%${a}`], [`add %ecx,%${low[a]}`], [`mov %${b},%${a}`], [`imul $${k},%ecx,%${low[a]}`]]);
}

// A count that changes with the lap, with the outer counter or at random.
function counted(): string[] {
  const h = 'V' + id++, body = Array.from({length: 1 + rnd(3)}, simple).flat(), a = low[pick(regs)];
  return pick([
    ['lea 1(%r8),%rcx', h + ':', ...body, pick(['dec %rcx', 'sub $1,%rcx']), `jnz ${h}`],
    ['lea 1(%r8),%ecx', h + ':', ...body, pick(['dec %ecx', 'add $-1,%ecx']), `jnz ${h}`],
    ['xor %ecx,%ecx', h + ':', ...body, 'inc %rcx', 'cmp %r8,%rcx', `${pick(['jl', 'jb'])} ${h}`],
    ['xor %ecx,%ecx', h + ':', ...body, 'inc %ecx', 'cmp %ecx,%r8d', `${pick(['jg', 'ja'])} ${h}`],
    ['mov %r8d,%ecx', h + ':', ...body, 'inc %ecx', `cmp $${rnd(1600)},%ecx`, `${pick(['jl', 'jb'])} ${h}`],
    [`mov %${a},%ecx`, 'and $63,%ecx', 'inc %ecx', h + ':', ...body, 'dec %ecx', `jnz ${h}`],
    [`mov %${a},%ecx`, 'and $63,%ecx', h + ':', ...body, 'dec %ecx', 'cmp $-3,%ecx', `jg ${h}`],
  ]);
}

function inner(): string[] {
  if (rnd(3) === 0) return counted();
  const h = 'I' + id++, n = 1 + rnd(24);
  return rnd(2)
    ? ['xor %ecx,%ecx', h + ':', ...some(1 + rnd(3), 'rcx'), 'inc %ecx', `cmp $${n},%ecx`, `${pick(['jne', 'jl', 'jb'])} ${h}`]
    : [`mov $${n},%ecx`, h + ':', ...some(1 + rnd(3), 'rcx'), 'dec %rcx', `jnz ${h}`];
}

// A pointer moves through a buffer, and the flags it leaves are kept.
function stream(): string[] {
  const h = 'S' + id++, n = pick([1, 7, 100, 900, 2000]), w = pick([8, 4]), k = rnd(200) - 100;
  const a = w === 8 ? 'rax' : 'eax', step = pick([`add $${w},%rbp`, `lea ${w}(%rbp),%rbp`]);
  const body = pick([
    [`mov %${a},(%rbp)`, step, `add $${k},%${a}`],
    [`add $${k},%${a}`, `mov %${a},(%rbp)`, step],
    [`mov %${a},(%rbp)`, `add $${k},%rax`, step],
    [`mov %${a},(%rbp)`, step],
    [`mov (%rbp),%${a}`, `mov %${a},4096(%rbp)`, step],
    [`mov (%rbp),%${a}`, `add %${a},%${w === 8 ? 'rdx' : 'edx'}`, step],
    [`mov (%rbp),%${a}`, `xor %${a},%${w === 8 ? 'rdx' : 'edx'}`, step],
    [`xor${w === 8 ? 'q' : 'l'} $${k},(%rbp)`, step],
    [`cmp${w === 8 ? 'q' : 'l'} $${k},(%rbp)`, 'setb %dl', 'movzbl %dl,%edx', 'add %rdx,%rbx', step],
  ]);
  return [`lea big+${8 * rnd(9)}(%rip),%rbp`, `mov $${n},%ecx`, h + ':', ...body, pick(['dec %ecx', 'sub $1,%ecx']), `jnz ${h}`,
    'pushfq', 'pop %rbp', 'and $0x8d5,%rbp', 'xor %rbp,48(%rsp)'];
}

// A search leaves in the middle of its lap: at a byte or past a run of it,
// forwards or backwards, by a branch taken to leave or taken to stay, and on
// the byte loaded in this lap or in the one before. Each byte of `text` recurs
// before both ends, so a search without a counter stops as well.
const letters = [32, 9, 65, 0];
const ends = letters.concat(letters).map(c => `.byte ${c}`);
function search(): string[] {
  const h = 'T' + id++, out = 'X' + id++, on = 'N' + id++, c = pick(letters), back = rnd(2) === 0;
  const at = pick([0, -1, 1]), step = [`${back ? 'sub' : 'add'} $1,%rbp`], leave = pick(['je', 'jne']);
  const load = [`${pick(['movzbl', 'movsbl'])} ${at}(%rbp),%eax`], test = [`cmp $${c},%al`];
  const exit = pick([[`${leave} ${out}`], [`${leave === 'je' ? 'jne' : 'je'} ${on}`, `jmp ${out}`, `${on}:`]]);
  const body = pick([
    [...load, ...test, ...exit, ...step], [...load, ...step, ...test, ...exit], [...step, ...load, ...test, ...exit],
    [...test, ...exit, ...load, ...step], [`cmpb $${c},${at}(%rbp)`, ...exit, ...step],
    [...load, `cmp ${pick([1, 64, 4096])}(%rbp),%al`, `jne ${out}`, ...step],
  ]);
  const count = rnd(2) || body.some(l => l.startsWith('cmp ') && l.includes('(')) ? pick([3, 100, 900]) : 0;
  return [`lea text+${rnd(4096)}(%rip),%rbp`, `mov $${count},%ecx`, h + ':', ...body,
    ...(count ? ['dec %ecx', `jnz ${h}`] : [`jmp ${h}`]), out + ':',
    'pushfq', 'pop %rbx', 'and $0x8d5,%rbx', 'add %rbp,%rbx', 'lea text(%rip),%rbp', 'sub %rbp,%rbx', 'xor %rbx,48(%rsp)',
    'add %rcx,48(%rsp)', 'add %rax,56(%rsp)'];
}

const eight = [0, 1, 2, 3, 4, 5, 6, 7];
function program(): string {
  id = 0;
  functions = [];
  const streams = rnd(3) === 0, laps = pick(streams ? [3, 40] : [3, 40, 150, 400, 1500]);
  const second = streams ? pick([stream, search])() : rnd(3) ? [] : inner();
  const body = [...some(rnd(3), null), ...inner(), ...some(rnd(3), null), ...second, ...some(rnd(2), null)];
  return ['lea src(%rip),%rsi', 'lea out(%rip),%rdi', ...regs.map(r => `mov $${rnd(3) ? rnd(100) : -rnd(1 << 30)},%${r}`),
    'pcmpeqd %xmm1,%xmm1', 'movdqa %xmm1,%xmm0', 'pxor %xmm2,%xmm2', 'sub $256,%rsp', 'and $-16,%rsp',
    // Rounding, denormals and precision that has or has not happened yet.
    `movl $${pick(['0x1f80', '0x1f80', '0x1fa0', '0x9fc0', '0x3f80', '0x5fa0', '0x7f80'])},(%rsp)`, 'ldmxcsr (%rsp)',
    ...[4, 5, 6].map(r => `movupd doubles+${8 * rnd(6)}(%rip),%xmm${r}`),
    ...eight.map(k => `movq $${rnd(50)},${8 * k}(%rsp)`),
    ...(rnd(2) ? [`mov $${laps},%r8`, 'O:', ...body, 'dec %r8', 'jnz O']
      : ['xor %r8d,%r8d', 'O:', ...body, 'inc %r8d', `cmp $${laps},%r8d`, `${pick(['jne', 'jl', 'jb'])} O`]),
    'pushfq', 'pop %r12', 'and $0x8d5,%r12', 'lea out+256(%rip),%rdi',
    ...[...regs, 'rcx', 'r8', 'r12'].map((r, k) => `mov %${r},${8 * k}(%rdi)`),
    ...eight.map(k => `mov ${8 * k}(%rsp),%rax\nmov %rax,${80 + 8 * k}(%rdi)`),
    'movdqu %xmm0,160(%rdi)', 'movdqu %xmm2,176(%rdi)',
    'movdqu %xmm4,192(%rdi)', 'movdqu %xmm5,208(%rdi)', 'movdqu %xmm6,224(%rdi)', 'stmxcsr 240(%rdi)',
    'lea out(%rip),%rsi', 'mov $25088,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $60,%eax', 'xor %edi,%edi', 'syscall', ...functions,
    '.data', '.balign 64', 'src:', ...Array.from({length: 32}, () => `.quad ${rnd(1 << 30)}`),
    'doubles:', ...doubles.map(v => `.quad ${v}`), '.balign 64', 'text:', ...ends, ...Array.from({length: 128}, () => `.fill ${1 + rnd(pick([4, 60, 300]))},1,${pick(letters)}`), ...ends,
    '.org text+20480', '.bss', '.balign 64', 'out: .skip 512', 'big: .skip 24576'].join('\n');
}

let n = 0;
while (performance.now() < until) {
  const text = program(), {bytes, native} = await assemble(text);
  n++;
  for (const [path, execute] of Object.entries(paths)) {
    const out: Buffer[] = [];
    let status: unknown;
    try {
      status = await execute(bytes, (_, b) => (out.push(Buffer.from(b)), b.length));
    } catch (e) { status = String(e); }
    if (status === native.status && Buffer.concat(out).equals(native.stdout)) continue;
    console.log(text);
    console.log(`seed ${name}: program ${n} (${path}) ends with ${status}, native with ${native.status}, or writes something else`);
    process.exit(1);
  }
}
console.log(`seed ${name}: ${n} programs exact`);
process.exit(0);
