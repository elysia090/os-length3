// Measure one SDK and compiler. Each sample starts a new Node process.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {cpus} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const compiler = dir => readFileSync(join(dir, 'compiler.wasm'));
const harness = digest(readFileSync(import.meta.filename));

async function sample(dir, input) {
  const {createElfRunner} = await import(pathToFileURL(join(dir, 'src/index.mjs')));
  const wasm = compiler(dir);
  const elf = Buffer.from(input, 'base64');
  let first, output;
  const t = performance.now();
  const run = await createElfRunner(wasm);
  const opened = performance.now();
  const status = await run(elf, (fd, bytes) => {
    const now = performance.now();
    assert.equal(fd, 1);
    assert.equal(first, undefined);
    first = now;
    output = Buffer.from(bytes);
    return bytes.length;
  }, {randomBytes: new Uint8Array(16)});
  const done = performance.now();
  assert.equal(status, 37);
  return {compiler: digest(wasm), stdout: output.toString('hex'), open: opened - t,
    first: first - t, done: done - t, tail: done - first};
}

const write = 'mov $1,%eax; mov $1,%edi; lea payload(%rip),%rsi; mov $1,%edx; syscall';
const exit = 'mov $60,%eax; mov $37,%edi; syscall';
const payload = 'payload: .ascii "x"';
const cases = {
  tiny: [write, exit, payload],
  nop: [write, '.rept 3072', 'nop', '.endr', exit, payload],
  carry: [write, 'mov $67,%eax; cmp $0,%al', '.rept 1500', 'adc $1,%al', '.endr',
    'mov %eax,%edi; and $255,%edi; mov $60,%eax; syscall', payload],
  repeat: [
    'jmp init', '.p2align 5',
    'init: mov $4096,%r11d; xor %r12d,%r12d; lea span(%rip),%r10',
    'span:', '.rept 4080', 'add $1,%r12d', '.endr',
    'dec %r11d; jz done; jmp *%r10',
    'done: cmp $16711680,%r12d; jne fail; push %r12; mov %rsp,%rsi',
    'mov $1,%edi; mov $8,%edx; mov $1,%eax; syscall', exit,
    'fail: mov $42,%edi; mov $60,%eax; syscall'
  ],
  indirect: [
    'xor %eax,%eax; mov $8,%r14d; movq $7,data(%rip)',
    'scan: lea loop(%rip),%r15; lea data(%rip),%rsi; mov $786432,%ecx; jmp *%r15',
    'loop: mov (%rsi),%rdx; add %rdx,%rax; add $8,%rsi; dec %ecx; jnz loop',
    'dec %r14d; jnz scan; push %rax; mov %rsp,%rsi',
    'mov $1,%edi; mov $8,%edx; mov $1,%eax; syscall', exit,
    '.bss', '.balign 4096', 'data: .zero 6291456'
  ]
};

// One case per solver and memory class. Each writes its 64-bit result once.
const report = r => [`push ${r}`, 'mov %rsp,%rsi; mov $1,%edi; mov $8,%edx; mov $1,%eax; syscall', exit];
const bss = n => ['.bss', '.balign 4096', `buf: .zero ${n}`, `out: .zero ${n}`];
const MiB = 4 << 20;
Object.assign(cases, {
  affine: ['xor %eax,%eax; mov $1,%ebx; mov $268435456,%rcx',
    'h: add %rbx,%rax; add $3,%rbx; dec %rcx; jnz h', ...report('%rax')],
  lcg: ['mov $12345,%eax; mov $6364136223846793005,%rbx; mov $1442695040888963407,%r9; mov $268435456,%rcx',
    'h: imul %rbx,%rax; add %r9,%rax; dec %rcx; jnz h', ...report('%rax')],
  quadratic: ['xor %ebx,%ebx; mov $1000000000000,%r8',
    'h: inc %rbx; mov %rbx,%rax; imul %rbx,%rax; cmp %r8,%rax; jb h', ...report('%rbx')],
  xorshift: ['mov $88172645463325252,%rax; mov $67108864,%rcx',
    'h: mov %rax,%rdx; shl $13,%rdx; xor %rdx,%rax; mov %rax,%rdx; shr $7,%rdx; xor %rdx,%rax',
    'mov %rax,%rdx; shl $17,%rdx; xor %rdx,%rax; dec %rcx; jnz h', ...report('%rax')],
  square: ['mov $3,%eax; mov $67108864,%rcx', 'h: imul %rax,%rax; add $7,%rax; dec %rcx; jnz h',
    'mov %rcx,%rax', ...report('%rax')],
  rare: ['xor %eax,%eax; xor %ebx,%ebx; mov $67108864,%rcx',
    'h: add $7,%rax; test $65535,%ecx; jnz s; imul %rax,%rbx; xor %rax,%rbx; rol $13,%rbx',
    's: dec %rcx; jnz h', 'xor %rbx,%rax', ...report('%rax')],
  chase: ['lea buf(%rip),%rsi; mov %rsi,%rdi; mov $4095,%ecx',
    'f: lea 8(%rdi),%rdx; mov %rdx,(%rdi); mov %rdx,%rdi; dec %ecx; jnz f',
    'mov %rsi,(%rdi); mov %rsi,%rdi; mov $67108864,%rcx',
    'h: mov (%rdi),%rdi; dec %rcx; jnz h', 'sub %rsi,%rdi', ...report('%rdi'), ...bss(32768)],
  getpid: ['mov $65536,%r12d', 'h: mov $39,%eax; syscall; dec %r12d; jnz h', 'mov %r12,%rax', ...report('%rax')],
  copy: ['lea buf(%rip),%rsi; lea out(%rip),%rdi; mov $' + MiB + ',%ecx',
    'h: movzbl (%rsi),%eax; mov %al,(%rdi); inc %rsi; inc %rdi; dec %ecx; jnz h', ...report('%rdi'), ...bss(MiB)],
  strlen: ['lea buf(%rip),%rdi; mov $' + MiB + ',%ecx; mov $1,%al; rep stosb; lea buf(%rip),%rdi',
    'h: cmpb $0,(%rdi); je d; inc %rdi; jmp h', 'd: lea buf(%rip),%rax; sub %rax,%rdi', ...report('%rdi'), ...bss(MiB + 4096)],
  store: ['lea buf(%rip),%rdi; mov $524288,%ecx; mov $7,%eax',
    'h: mov %rax,(%rdi); add $8,%rdi; add $3,%rax; dec %ecx; jnz h', 'mov buf+80(%rip),%rax', ...report('%rax'), ...bss(MiB)],
  call: ['xor %eax,%eax; mov $1,%ebx; mov $16777216,%rcx; jmp h', 'f: add %rbx,%rax; add $3,%rbx; ret',
    'h: call f; dec %rcx; jnz h', ...report('%rax')],
  nested: ['xor %eax,%eax; mov $65536,%r8', 'o: mov $1024,%ecx', 'h: add %rcx,%rax; dec %ecx; jnz h',
    'add $5,%rax; dec %r8; jnz o', ...report('%rax')],
  horner: ['lea buf(%rip),%rsi; mov $' + MiB + ',%ecx; xor %edx,%edx; movb $9,100(%rsi)',
    'h: movzbl (%rsi),%eax; imul $31,%rdx,%rdx; add %rax,%rdx; inc %rsi; dec %ecx; jnz h', ...report('%rdx'), ...bss(MiB)],
});

function median(values) {
  const sorted = values.toSorted((a, b) => a - b);
  return (sorted[Math.floor((sorted.length - 1) / 2)] + sorted[Math.floor(sorted.length / 2)]) / 2;
}

async function measure(source, trials) {
  assert.equal(process.platform + '/' + process.arch, 'linux/x64', 'native Linux x86-64 required');
  const dir = resolve(source);
  const wasm = compiler(dir), hash = digest(wasm);
  process.env.SODS_WASM = join(dir, 'compiler.wasm');
  const {assemble} = await import('../runtime/support.mjs');
  console.log(JSON.stringify({node: process.version, v8: process.versions.v8, cpu: cpus()[0].model,
    platform: process.platform + '/' + process.arch, harness, compiler: hash,
    compilerBytes: wasm.length, trials, unit: 'ms'}));
  for (const [workload, lines] of Object.entries(cases)) {
    const {bytes, native} = await assemble(lines.join('\n'));
    assert.ifError(native.error);
    assert.equal(native.status, 37);
    assert.equal(native.stderr.length, 0);
    const rows = [];
    for (let i = 0; i < trials; i++) {
      const args = [import.meta.filename, '--sample', dir, bytes.toString('base64')];
      const {stdout, compiler, ...times} = JSON.parse(execFileSync(process.execPath, args));
      assert.equal(compiler, hash);
      assert.equal(stdout, native.stdout.toString('hex'));
      rows.push(times);
    }
    const summary = {};
    for (const field of ['open', 'first', 'done', 'tail']) {
      const times = rows.map(x => x[field]);
      summary[field] = {median: median(times), min: Math.min(...times), max: Math.max(...times)};
    }
    console.log(JSON.stringify({workload, elf: digest(bytes), summary, rows}));
  }
}

const [source, trials, input] = process.argv.slice(2);
if (source === '--sample') console.log(JSON.stringify(await sample(trials, input)));
else {
  assert.ok(source && Number.isSafeInteger(+trials) && +trials > 0,
    'node test/timing/direct.mjs SODS_DIR TRIAL_COUNT');
  await measure(source, +trials);
}
