import assert from 'node:assert/strict';
import {test} from 'node:test';

import {assemble, equivalent, instantiate, module, report16} from './support.mjs';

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
