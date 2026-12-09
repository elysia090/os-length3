// Small private RAM image. It states the page-table locations and prescribed
// guest instruction bytes; it contains neither an address walker nor a CPU.
const n=BigInt;
export const root=0x1000n, start=(1n<<39n)|(1n<<30n)|(1n<<21n)|(10n<<12n),
  off=0x250n, first=0x70000n, second=0x98000n, replacement=0xb0000n,
  cells=[root+8n,0x20008n,0x21008n,0x22050n,0x22058n],nx=1n<<63n,
  sample=0xd1763985c40a2bf0n, entry=0x10100n;
const links=[0x20000n,0x21000n,0x22000n,first,second];
export const refs=[...cells,...[first+off,first+4092n,second].flatMap(a=>Array.from({length:8},(_,i)=>a+n(i)))];
export const targetCode=[0x41,0xba,0xef,0xcd,0xab,0x89,0xcd,0x80]; // mov r10d,0x89abcdef ; int 0x80
export function image({flags=[7n,7n,7n,7n,7n],op='read',seam=false,where,custom,frames=384}={}){
  const words=[],bytes=[],word=(a,v)=>words.push([n(a),n(v)]),byte=(a,v)=>bytes.push([n(a),v]);
  const code=(a,arr)=>arr.forEach((v,i)=>byte(n(a)+n(i),v));
  for(const [addr,dst] of [[0x1000,0x2000],[0x2000,0x3000],[0x3000,0x4000]])word(addr,dst|7);
  // The test-only firmware island is unrelated to the target PML4 branch.
  for(const page of [0x10,0x12,0x14,0x15,0x18,0x19,0x1a,0x22])word(0x4000+page*8,page*4096|7);
  for(let i=0;i<cells.length;i++)word(cells[i],links[i]|flags[i]);
  for(const [a,v] of [[0x14008,0x00af9b000000ffffn],[0x14010,0x00cf93000000ffffn],
      [0x14018,0x00affb000000ffffn],[0x14020,0x00cff3000000ffffn],
      [0x14028,0x00008b0180000067n],[0x14030,0n],[0x18004,0x13000n]])word(a,v);
  for(const [vector,handler,dpl] of [[13,0x10020,0],[14,0x10030,0],[128,0x10040,3]]){
    const at=n(handler);word(0x15000+16*vector,(at&0xffffn)|(8n<<16n)|(n(0x8e|(dpl<<5))<<40n)|((at>>16n)<<48n));
    word(0x15008+16*vector,0n);
  }
  code(0x10020,[0xb0,13,0xe6,0xe8,0xf4]); code(0x10030,[0xb0,14,0xe6,0xe8,0xf4]);
  code(0x10040,[0xe6,0xe9,0xf4]);
  code(entry,custom??(op==='read'?[0x4c,0x8b,0x17,0xcd,0x80]:
    op==='write'?[0x4c,0x89,0x17,0xcd,0x80]:[0xff,0xe7])); // MOV r10,[rdi] / MOV [rdi],r10 / JMP rdi
  for(const [a,values] of [[first+off,[0x16,0x73,0x28,0xa4,0x87,0x9a,0x31,0xd4]],
    [first+4088n,[4,7,11,14,18,23,25,29]],[second,[33,37,41,45,49,53,57,61]],
    [replacement+off,[0x61,0x23,0x8c,0x46,0x72,0x8f,0x21,0xb5]]])code(a,values);
  if(op==='fetch'){
    if(seam){code(first+4092n,targetCode.slice(0,4));code(second,targetCode.slice(4));}
    else code(first+off,targetCode);
  }
  return {words,bytes,frames,va:where??(start+(seam?4092n:off))};
}
export function raw(image){
  const out=Buffer.alloc(image.frames*4096);
  for(const [a,v] of image.words)out.writeBigUInt64LE(v,Number(a));
  for(const [a,v] of image.bytes)out[Number(a)]=v;
  return out;
}
// Map the final 4K page of a canonical half without changing the firmware.
// The final high page can be followed by VA zero (ordinary 64-bit wrap).
export function top(p,upper){
  const r=upper?511n:255n;
  p.words.push([root+8n*r,0x30007n],[0x30ff8n,0x31007n],[0x31ff8n,0x32007n],
    [0x32ff8n,first|7n],[0x4000n,second|7n]);
  p.va=upper?0xfffffffffffffffcn:0x00007ffffffffffcn;
  return p;
}
