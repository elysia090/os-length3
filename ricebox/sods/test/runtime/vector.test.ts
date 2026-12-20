import {test} from 'node:test';

import {equivalent, report16} from './support.ts';

test('integer vector moves, unpack, comparison and masks match native', async () => {
  await equivalent(
      `mov $0x80017fff80553300,%rax
movq %rax,%xmm0
punpcklqdq %xmm0,%xmm0
mov $0xfedcba9876543210,%rax
movq %rax,%xmm1
pxor %xmm2,%xmm2
pcmpgtb %xmm2,%xmm0
paddw %xmm1,%xmm0
psubd %xmm1,%xmm0
pmovmskb %xmm0,%ebx
movq %xmm0,%rax
${report16}`,
      [1, 8192]);
});

test('low and high packed moves preserve the untouched half', async () => {
  await equivalent(
      `sub $64,%rsp
mov $0x123456789abcdef0,%rax
movq %rax,%xmm0
punpcklqdq %xmm0,%xmm0
mov $0x1122334455667788,%rax
movq %rax,%xmm1
punpcklqdq %xmm1,%xmm1
movlhps %xmm1,%xmm0
movups %xmm0,(%rsp)
movhlps %xmm0,%xmm1
movups %xmm1,16(%rsp)
movhps (%rsp),%xmm0
movlps 24(%rsp),%xmm0
movhps %xmm0,32(%rsp)
movlps %xmm0,40(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $48,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`,
      [1, 8192]);
});

test('packed register shuffles preserve lane order and untouched words', async () => {
  let code = `sub $4096,%rsp
mov %rsp,%r12
mov $0x7766554433221100,%rax
movq %rax,%xmm0
mov $0xffeeddccbbaa9988,%rax
movq %rax,%xmm1
punpcklqdq %xmm1,%xmm0
`;
  let at = 0;
  for (const op of ['pshufd', 'pshuflw', 'pshufhw'])
    for (const imm of [0, 27, 78, 114, 228, 255]) {
      code += `${op} $${imm},%xmm0,%xmm2
movups %xmm2,${at}(%r12)
`;
      at += 16;
    }
  code += `mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${at},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('packed selections and immediate shifts match native lanes', async () => {
  let code = `sub $4096,%rsp
mov %rsp,%r12
mov $0x87654321fedcba98,%rax
movq %rax,%xmm0
mov $0x7766554433221100,%rax
movq %rax,%xmm1
punpcklqdq %xmm1,%xmm0
`;
  let at = 0;
  for (const op of ['shufps', 'shufpd'])
    for (const count of [0, 1, 2, 3, 27, 78, 114, 228, 255]) {
      code += `movdqa %xmm0,%xmm2
${op} $${count},%xmm1,%xmm2
movups %xmm2,${at}(%r12)
`;
      at += 16;
    }
  for (const op
           of ['psllw', 'pslld', 'psllq', 'psrlw', 'psrld', 'psrlq', 'psraw', 'psrad', 'pslldq',
               'psrldq']) {
    for (const count of [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255]) {
      code += `movdqa %xmm0,%xmm2
${op} $${count},%xmm2
movups %xmm2,${at}(%r12)
`;
      at += 16;
    }
  }
  code += `mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${at},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('PADDQ wraps the two qwords independently for register and memory inputs', async () => {
  await equivalent(
      `sub $32,%rsp
movdqa a(%rip),%xmm1
paddq b(%rip),%xmm1
movdqu %xmm1,(%rsp)
paddq %xmm1,%xmm1
movdqu %xmm1,16(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $32,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
.balign 16
a:.quad -1,0x7fffffffffffffff
b:.quad 1,2`,
      [1, 8192]);
});

test('MMX and XMM byte extrema, unpack and shifts share lane semantics', async () => {
  await equivalent(
      `sub $64,%rsp
movq a(%rip),%mm1
movq b(%rip),%mm2
pminub %mm2,%mm1
movq %mm1,(%rsp)
pmaxub a(%rip),%mm2
movq %mm2,8(%rsp)
punpckhbw %mm2,%mm1
psraw $4,%mm1
paddq %mm1,%mm2
movq %mm1,16(%rsp)
movq %mm2,24(%rsp)
emms
movdqa a(%rip),%xmm1
movdqa b(%rip),%xmm2
pminub %xmm2,%xmm1
pmaxub a(%rip),%xmm2
movdqu %xmm1,32(%rsp)
movdqu %xmm2,48(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $64,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
.balign 16
a:.quad 0x81ff853cfef011aa,0x007f80ff00112233
b:.quad 0xeb7f0026e180243e,0x7700808044556677`,
      [1, 8192]);
});
