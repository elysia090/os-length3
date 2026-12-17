// A distributable frame may detach only portable, nonoverlapping initial
// writes. It carries alternate shared and unshared import heads; no other
// module bytes differ between the heads.
import {imageCode, initializers, memoryImports, wasmSections, WasmInput, type Initializers, type Segment} from '../../host/wasm-image.ts';
export type {Segment};

const fail = (why: string): never => { throw new Error('ricebox: unsupported prepared WebAssembly: '+why); };
export function frameInput(bytes: Uint8Array, headLimit: number) {
  const sections=wasmSections(bytes);
  let memory:ReturnType<typeof memoryImports>[number]|undefined, data:Initializers|null=null;
  for (const {id,body,end} of sections) {
    if (id===2) [memory]=memoryImports(new WasmInput(bytes,body,end),'published');
    if (id===11) data=initializers(new WasmInput(bytes,body,end),'published',memory);
  }
  const segments=data?.segments??[];
  if (segments.length && sections.some(({id})=>id===8))
    fail('start function could observe initial data before it is installed');
  const ordered=[...segments].sort((a,b)=>a.offset-b.offset);
  if (ordered.some((p,i)=>i>0 && ordered[i-1]!.offset+ordered[i-1]!.bytes.length>p.offset))
    fail('overlapping initial data');
  const first=memory ? memory.flags+1 : 8;
  if (first>headLimit) fail('memory import outside first frame');
  const head=bytes.subarray(0,first),sharedHead=memory?Uint8Array.from(head):undefined;
  if (sharedHead && memory) sharedHead[memory.flags]=3;
  return {head,sharedHead,code:imageCode(bytes,sections,first,data),segments};
}
