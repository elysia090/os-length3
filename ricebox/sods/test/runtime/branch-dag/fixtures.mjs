// Ordinary Linux ELF guests. Reuse the identical original mixed load loop;
// never remove a real guest load from the default engine. The comparator
// changes how EBX receives 3 but retains all hot guest branches and retirement.
export const registerCarry=(report)=>["mov $5000000,%r11d","mov $-1,%rax","mov $-1,%rdx","xor %ebx,%ebx","stc","again: adc $0,%rax","inc %rbx","sbb $0,%rdx","dec %r11","jnz again",report].join("\n");
export const diamond=(report,{source="load",bias="alternating"}={})=>[
  source==="same-pc"?"mov $3,%rsi":"lea datum(%rip),%rsi","mov $3900000,%ecx","xor %eax,%eax",...(source==="reg"?["mov $3,%r14d"]:[]),"call header",report,
  "header:",source==="load"?"mov (%rsi),%ebx":source==="reg"?"mov %r14d,%ebx":"mov %esi,%ebx",
  bias==="alternating"?"test $1,%eax":"test $7,%ecx",bias==="short7of8"?"jnz even":"jz even",
  "add %ebx,%eax","jmp tail","even: add $1,%eax","tail: dec %ecx","jnz header","ret",
  ".section .rodata","datum: .long 3"].join("\n");
export function hotFixtures(report) {return {
    branchLoad:diamond(report), branchReg:diamond(report,{source:"reg"}),
    short7of8:diamond(report,{source:"reg",bias:"short7of8"}), registerCarry:registerCarry(report),
    registerSamePc:diamond(report,{source:"same-pc"})};}
