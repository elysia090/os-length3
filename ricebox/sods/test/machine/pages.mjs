// An explicit guest-physical image shared by the Wasm candidate and by KVM.
// No function here translates a virtual address. The manifest independently
// names each intended physical destination, PTE and instruction observation.
export const ramBytes=6*1024*1024, A=0x1000n, B=0xb000n, IP=0x10000n;
export const linear=(a,b,c,d,off=0)=>
  BigInt.asUintN(64,BigInt.asIntN(48,(BigInt(a)<<39n)|(BigInt(b)<<30n)|
    (BigInt(c)<<21n)|(BigInt(d)<<12n)|BigInt(off)));
const main=(pt,off)=>linear(1,6,17,pt,off);
export const readCases=[
  ['small',main(257,0x3ab),0x703abn,0xb3,4],
  ['same-frame-offset',main(257,0xfff),0x70fffn,0x6e,4],
  ['physical-alias',main(258,0x3ab),0x703abn,0xb3,4],
  ['same-slot-other-frame',main(289,0x3ab),0x713abn,0x91,4],
  ['upper-canonical',linear(511,510,2,257,0x321),0x72321n,0x5e,4],
  ['equal-low32-not-same-page',linear(511,6,17,257,0x3ab),0x733abn,0xd7,4],
  ['end-of-lower-canonical',0x00007fffffffffffn,0x74fffn,0xb5,4],
  ['start-of-upper-canonical',0xffff800000000000n,0x75000n,0xc6,4],
  ['large-2m-start',linear(1,7,23,0,0x111),0x200111n,0xa4,3],
  ['large-2m-other-4k',linear(1,7,23,332,0x321),0x34c321n,0x6b,3],
  ['large-2m-end',linear(1,7,23,511,0xfff),0x3fffffn,0x51,3],
  ['large-1g-start',linear(1,8,0,92,0x52),0x5c052n,0xc3,2],
  ['large-1g-other-2m',linear(1,8,2,2,0xeb),0x4020ebn,0x85,2],
];
export const bCase=['root-B',main(257,0x3ab),0x903abn,0x74,4];
export const faultCases=[
  ['absent-PML4',linear(2,0,0,0),-3,1],['absent-PDPT',linear(1,9,0,0),-3,2],
  ['absent-PD',linear(1,6,18,0),-3,3],['absent-PT',main(280,0),-3,4],
  ['PS-on-PML4',linear(3,0,0,0),-4,1],['misaligned-1G',linear(1,10,0,0),-4,2],
  ['misaligned-2M',linear(1,7,22,0),-4,3],['reserved-physical-bit',main(281,0),-4,4],
  ['not-present-wins',main(282,0),-3,4],
  ['noncanonical-positive',0x0000800000000000n,-2,0],
  ['noncanonical-negative',0xffff000000010000n,-2,0]
];
export const external=['unbacked-real-GPA',main(283,0x237),0x100080237n];
export const tableOutside=linear(4,0,0,0); // >4GiB table may not alias the low mapping.
export function physicalImage(physicalBits=39){
  const words=[],bytes=[];
  const link=(page,index,entry)=>words.push([BigInt(page+index*8),BigInt(entry)]);
  const byte=(at,v)=>bytes.push([BigInt(at),v]);
  const f=n=>BigInt(n)|7n, large=n=>f(n)|0x1080n; // PS and large-page PAT bit are both on.
  for(const root of [Number(A),Number(B)])link(root,0,f(0x2000));
  link(0x2000,0,f(0x3000));link(0x3000,0,f(0x4000));
  for(const at of [0x10000,0x12000,0x14000,0x15000])link(0x4000,at>>12,f(at));
  // Test-only real long-mode code, IDT handlers, stack and GDT. Either read one
  // byte and OUT it, or let #GP/#PF report its vector and real exception frame.
  for(const [at,code] of [[0x10000,[0x8a,0x07,0xe6,0xe9,0xf4]],
      [0x10020,[0xb0,13,0xe6,0xe8,0xf4]],[0x10030,[0xb0,14,0xe6,0xe8,0xf4]]])
    code.forEach((v,i)=>byte(at+i,v));
  words.push([0x14008n,0x00af9b000000ffffn],[0x14010n,0x00cf93000000ffffn]);
  for(const [vector,at] of [[13,0x10020n],[14,0x10030n]]){
    const low=(at&0xffffn)|(8n<<16n)|(0x8en<<40n)|((at>>16n)<<48n);
    words.push([BigInt(0x15000+16*vector),low],[BigInt(0x15008+16*vector),0n]);
  }
  link(Number(A),1,f(0x20000));link(0x20000,6,f(0x21000));link(0x21000,17,f(0x22000));
  link(0x22000,257,f(0x70000)|(1n<<63n)|128n); // XD and 4K PAT do not block a supervisor read
  link(0x22000,258,f(0x70000));link(0x22000,289,f(0x71000));
  link(Number(B),1,f(0x23000));link(0x23000,6,f(0x25000));link(0x25000,17,f(0x29000));link(0x29000,257,f(0x90000));
  link(Number(A),511,f(0x26000));link(0x26000,510,f(0x27000));link(0x27000,2,f(0x28000));link(0x28000,257,f(0x72000));
  link(0x26000,6,f(0x2a000));link(0x2a000,17,f(0x2b000));link(0x2b000,257,f(0x73000));
  link(Number(A),255,f(0x2c000));link(0x2c000,511,f(0x2d000));link(0x2d000,511,f(0x2e000));link(0x2e000,511,f(0x74000));
  link(Number(A),256,f(0x2f000));link(0x2f000,0,f(0x30000));link(0x30000,0,f(0x31000));link(0x31000,0,f(0x75000));
  link(0x20000,7,f(0x24000));link(0x24000,23,large(0x200000));link(0x20000,8,large(0));
  link(Number(A),3,f(0x20000)|128n);link(0x20000,10,large(0x2000));link(0x24000,22,large(0x202000));
  link(0x22000,281,(1n<<BigInt(Math.min(physicalBits,51)))|f(0x70000));link(0x22000,282,1n<<50n);
  link(0x22000,283,(1n<<32n)|f(0x80000));byte(0x80237,0x4d);link(Number(A),4,(1n<<32n)|f(0x2000));
  for(const [,,pa,value] of [...readCases,bCase]) bytes.push([pa,value]);
  return {words,bytes};
}
export function rawImage(physicalBits){
  const raw=Buffer.alloc(ramBytes),data=physicalImage(physicalBits);
  for(const [at,v] of data.words)raw.writeBigUInt64LE(v,Number(at));
  for(const [at,v] of data.bytes)raw[Number(at)]=v;
  return raw;
}
