import type {ProgramImage} from '../../src/sdk/index.ts';
import {rawOwner} from './raw-owner.ts';
import assert from 'node:assert/strict';
import {readCompiler,assemble} from './support.ts';
import {open} from '../../src/sdk/index.ts';
const compiler=await readCompiler();
export const translate=await open(compiler);
// Two independently reached indirect targets have identical machine bytes.
// Each repeats long enough to earn its own region, once in every process. An
// indirect jump keeps both out of the code proved at launch.
// The result depends on the owner's argc rather than either target address.
export const guest=await assemble(`mov (%rsp),%r9
add $35,%r9
cmp $37,%r9
je other
lea a(%rip),%r11
jmp invoke
other: lea b(%rip),%r11
invoke: mov $5000,%ebx
jmp *%r11
a: lea 1(%r9),%edi
dec %ebx
jnz a
mov $60,%eax
syscall
b: lea 1(%r9),%edi
dec %ebx
jnz b
mov $60,%eax
syscall`);
assert.equal(guest.native.status,37);

export function raw(image: ProgramImage,module: WebAssembly.Module,argc: number) {
  const root=rawOwner(new WebAssembly.Instance(module,{io:{write(){assert.fail('unexpected write');}}}).exports);
  const resume=image.connect(root),hooks=[root.__indirect_function_table.length-2,root.__indirect_function_table.length-1],args=Array.from({length:argc},(_,i)=>i?'x':'guest');
  const str=new TextEncoder().encode(args.join('\0')+'\0'),p=root.strings(str.length)>>>0;
  new Uint8Array(root.memory.buffer,p,str.length).set(str);
  const lengths=new DataView(root.memory.buffer,root.lengths.value>>>0);
  args.forEach((arg,i)=>lengths.setUint32(4*i,arg.length,true));
  assert.equal(root.run(argc,0,str.length,0n,0n),-2);
  const receiptSize=root.sods_learning_export(1)>>>0;
  return {root,resume,hooks,
    receipt:Buffer.from(new Uint8Array(root.memory.buffer,root.sods_input_pointer()>>>0,receiptSize)),
    bytes:Buffer.from(new Uint8Array(root.memory.buffer,root.sods_loop_pointer()>>>0,root.sods_loop_length()>>>0))};
}
export async function owners(){
  const image=translate(guest.bytes),module=await image.module(),a=raw(image,module,1),b=raw(image,module,2);
  assert.notEqual(a.root.memory,b.root.memory);
  assert.notEqual(a.root.__indirect_function_table,b.root.__indirect_function_table);
  assert.equal(a.root.sods_pc(),guest.symbols.get('a'));assert.equal(b.root.sods_pc(),guest.symbols.get('b'));
  assert.notDeepEqual(a.receipt,b.receipt);
  assert.deepEqual(a.bytes,b.bytes);return {image,module,a,b};
}
