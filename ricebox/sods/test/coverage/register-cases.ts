// Register loops for areas 1-4, 6, 8 and 9 of the coverage list. Each
// folds every live register into the exit code, so restoration is checked.
export const fold = (...r: string[]) => [...r.map(x => `xor ${x},%rax`), 'mov %rax,%rdx', 'shr $32,%rdx', 'xor %rdx,%rax',
  'mov %rax,%rdx', 'shr $16,%rdx', 'xor %rdx,%rax', 'mov %rax,%rdx', 'shr $7,%rdx', 'xor %edx,%eax',
  'mov %eax,%edi', 'and $127,%edi', 'mov $60,%eax', 'syscall'];
export const count = (n: number) => `mov $${n},%rcx`;
type P = {id: string; name: string; code: (n: number) => string[]; sizes?: [number, number]};
export const probes: P[] = [
  {id: '2.1', name: 'affine', code: n => ['xor %eax,%eax', 'mov $1,%ebx', count(n), 'h: add %rbx,%rax', 'add $3,%rbx', 'dec %rcx', 'jnz h', ...fold('%rbx')]},
  {id: '2.2', name: 'cubic triangle', code: n => ['xor %eax,%eax', 'xor %ebx,%ebx', 'mov $5,%esi', count(n), 'h: add %rbx,%rax', 'add %rsi,%rbx', 'inc %rsi', 'dec %rcx', 'jnz h', ...fold('%rbx', '%rsi')]},
  {id: '2.2', name: 'cross term xy', code: n => ['xor %eax,%eax', 'mov $2,%ebx', 'mov $7,%esi', count(n), 'h: mov %rbx,%rdx', 'imul %rsi,%rdx', 'add %rdx,%rax', 'add $3,%rbx', 'add $5,%rsi', 'dec %rcx', 'jnz h', ...fold('%rbx', '%rsi')]},
  {id: '2.3', name: 'quadratic guard', code: n => ['xor %eax,%eax', 'mov $' + n + ',%r8', 'imul %r8,%r8', 'h: inc %rax', 'mov %rax,%rdx', 'imul %rax,%rdx', 'cmp %r8,%rdx', 'jb h', ...fold('%rdx')]},
  {id: '2.5', name: 'x=x*x+c divergent', code: n => ['mov $3,%eax', count(n), 'h: imul %rax,%rax', 'add $7,%rax', 'dec %rcx', 'jnz h', ...fold()], sizes: [1 << 20, 1 << 24]},
  {id: '2.6', name: 'xorshift feedback', code: n => ['mov $88172645463325252,%rax', count(n), 'h: mov %rax,%rdx', 'shl $13,%rdx', 'xor %rdx,%rax', 'mov %rax,%rdx', 'shr $7,%rdx', 'xor %rdx,%rax', 'dec %rcx', 'jnz h', ...fold()], sizes: [1 << 20, 1 << 24]},
  {id: '3.1', name: 'unobserved nonlinear dead', code: n => ['xor %eax,%eax', 'mov $3,%ebx', count(n), 'h: imul %rbx,%rbx', 'inc %rbx', 'add $2,%rax', 'dec %rcx', 'jnz h', 'xor %ebx,%ebx', ...fold()]},
  {id: '3.2', name: 'x-y cancels disturbance', code: n => ['xor %eax,%eax', 'mov $9,%ebx', 'mov $3,%esi', 'xor %edi,%edi', 'h: add %rsi,%rax', 'add %rsi,%rbx', 'imul %rsi,%rsi', 'inc %rsi', 'inc %rdi', 'mov %rbx,%rdx', 'sub %rax,%rdx', 'add %rdi,%rdx', 'cmp $' + n + ',%rdx', 'jb h', 'xor %eax,%eax', 'xor %ebx,%ebx', 'xor %esi,%esi', ...fold('%rdi')]},
  {id: '4.2', name: 'LCG s=1 restore', code: n => ['mov $12345,%eax', 'mov $6364136223846793005,%rbx', count(n), 'mov $1442695040888963407,%r9', 'h: imul %rbx,%rax', 'add %r9,%rax', 'dec %rcx', 'jnz h', ...fold()]},
  {id: '4.2', name: 'reversal s=2', code: n => ['mov $5,%eax', 'xor %ebx,%ebx', count(n), 'h: neg %rax', 'add $11,%rax', 'add %rax,%rbx', 'dec %rcx', 'jnz h', ...fold('%rbx')]},
  {id: '4.2', name: 'rotation s=3', code: n => ['mov $1,%eax', 'mov $2,%ebx', 'mov $3,%esi', 'xor %edi,%edi', count(n), 'h: xchg %rax,%rbx', 'xchg %rbx,%rsi', 'add %rax,%rdi', 'dec %rcx', 'jnz h', ...fold('%rbx', '%rsi', '%rdi')]},
  {id: '4.4', name: 'x=3x guard x==target', code: n => ['mov $1,%eax', 'mov $3,%ebx', 'mov $' + n + ',%r8', 'xor %ecx,%ecx', 'h: imul %rbx,%rax', 'inc %rcx', 'cmp %r8,%rcx', 'jne h', ...fold('%rcx')]},
  {id: '6.7', name: 'signed jl (SF xor OF)', code: n => ['mov $-1000,%rax', 'mov $' + n + ',%rbx', 'sub $1000,%rbx', 'h: inc %rax', 'cmp %rbx,%rax', 'jl h', ...fold('%rbx')]},
  {id: '6.7', name: 'jbe (CF or ZF)', code: n => ['xor %eax,%eax', 'mov $' + n + ',%rbx', 'h: add $1,%rax', 'cmp %rbx,%rax', 'jbe h', ...fold('%rbx')]},
  {id: '6.7', name: 'two exits (OR)', code: n => ['xor %eax,%eax', 'mov $' + n + ',%rbx', 'h: add $3,%rax', 'cmp $' + (3 * n + 7) + ',%rax', 'je d', 'dec %rbx', 'jnz h', 'd:', ...fold('%rbx')]},
  {id: '6.7', name: 'AND of equalities', code: n => ['xor %eax,%eax', 'xor %ebx,%ebx', 'h: add $1,%rax', 'add $3,%rbx', 'cmp $' + n + ',%rax', 'jb h', 'mov %rbx,%rdx', 'and $7,%edx', 'cmp $5,%edx', 'jne h', ...fold('%rbx')]},
  {id: '6.8', name: 'unknown predicate P and u', code: n => ['lea buf(%rip),%rsi', 'movb $1,' + (n % 4093) + '(%rsi)', 'xor %eax,%eax', 'h: inc %rax', 'test $4095,%eax', 'jnz h', 'mov %rax,%rdx', 'shr $12,%rdx', 'and $4095,%edx', 'cmpb $0,(%rsi,%rdx)', 'je h', ...fold(), '.bss', 'buf: .skip 4096'], sizes: [1 << 12, 1 << 12]},
  {id: '1.5', name: 'output every 2^12 laps', code: n => ['xor %ebx,%ebx', count(n), 'h: add $5,%rbx', 'test $4095,%ecx', 'jnz s', 'push %rcx', 'mov %bl,out(%rip)', 'mov $1,%eax', 'mov $1,%edi', 'lea out(%rip),%rsi', 'mov $1,%edx', 'syscall', 'pop %rcx', 's: dec %rcx', 'jnz h', 'mov %rbx,%rax', ...fold(), '.bss', 'out: .skip 8'], sizes: [1 << 18, 1 << 22]},
  {id: '8.3', name: 'warp, step, warp', code: n => ['xor %eax,%eax', 'xor %ebx,%ebx', count(n), 'h: add $7,%rax', 'test $65535,%ecx', 'jnz s', 'imul %rax,%rbx', 'xor %rax,%rbx', 'rol $13,%rbx', 's: dec %rcx', 'jnz h', ...fold('%rbx')], sizes: [1 << 20, 1 << 26]},
  {id: '9.3', name: 'event every 2^10 laps', code: n => ['xor %eax,%eax', count(n), 'h: add $5,%rax', 'test $1023,%ecx', 'jnz s', 'push %rax', 'push %rcx', 'mov $39,%eax', 'syscall', 'pop %rcx', 'pop %rax', 's: dec %rcx', 'jnz h', ...fold()], sizes: [1 << 18, 1 << 22]},
  {id: '9.4', name: 'pointer chase', code: n => ['lea buf(%rip),%rsi', 'mov %rsi,%rdi', 'mov $255,%ecx', 'f: lea 8(%rdi),%rdx', 'mov %rdx,(%rdi)', 'mov %rdx,%rdi', 'dec %ecx', 'jnz f', 'mov %rsi,(%rdi)', 'mov %rsi,%rdi', count(n), 'h: mov (%rdi),%rdi', 'dec %rcx', 'jnz h', 'sub %rsi,%rdi', 'mov %rdi,%rax', ...fold(), '.bss', 'buf: .skip 4096'], sizes: [1 << 20, 1 << 24]},
];
