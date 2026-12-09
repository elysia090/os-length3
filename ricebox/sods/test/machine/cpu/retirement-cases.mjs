// The expected contract names architectural outcomes, not implementation paths.
export const prefix=0x8877665544332211n,unchangedCount=0xa411bab000000009n;
export const faults=[
  ['scalar_store',14,2,0x22000],['scalar_load',14,0,0x22000],
  ['scalar_rmw',14,2,0x22000],['scalar_ro',14,3,0x26020],
  ['repeat_store',14,2,0x22000],['repeat_back',14,2,0x22ffd],
  ['repeat_copy',14,2,0x22000],['repeat_src',14,0,0x22000],
  ['repeat_both',14,0,0x22000],['repeat_readonly',14,3,0x26020],
  ['source_gp',13,0,0],['huge_count',14,2,0x22000],
  ['fetch_late',14,16,0x2e000],['bad_src_bus_dst',14,0,0x22000]
];
export const halts=['scalar_ok','compare_ro','empty','empty32','plain32',
  'overlap_fwd','overlap_back','alias_back','bulk','one','fault_not_taken','string_widths'];
export const shadows=[
  ['sti_mov','after_sti_mov',37],['sti_sti','after_double_sti',0],
  ['ss_sti','after_ss_sti',21],['sti_ss','after_sti_ss',33],
  ['sti_ss_ss','after_double_ss',0],['popf_if','after_popf',0]
];
export const area=(m,start=0x20000,length=0xa000)=>Buffer.from(Array.from({length},(_,i)=>m.physical8(BigInt(start+i))));
export function scalarCopy(buf,from,to,count,width,stride) {
  for(let i=0;i<count;i++,from+=stride,to+=stride){
    const element=Buffer.from(buf.subarray(from,from+width));element.copy(buf,to);
  }
}
export function expectedRAM(f,name){
  const ram=Buffer.from(f.ram);ram.writeBigUInt64LE(prefix,0x20800);
  switch(name){
    case 'scalar_ok':ram.writeBigUInt64LE(BigInt.asUintN(64,ram.readBigUInt64LE(0x20ffd)-127n),0x20ffd);break;
    case 'repeat_store':case 'repeat_back':{
      let at=name==='repeat_store'?0x21ff1:0x23009,step=name==='repeat_store'?4:-4;
      for(let i=0;i<3;i++,at+=step)ram.writeUInt32LE(Number(prefix&0xffffffffn),at);
      break;
    }
    case 'repeat_copy':scalarCopy(ram,0x24041,0x21ff1,3,4,4);break;
    case 'repeat_src':scalarCopy(ram,0x21ff1,0x23122,3,4,4);break;
    case 'huge_count':ram.fill(Number(prefix&255n),0x21ffe,0x22000);break;
    case 'plain32':scalarCopy(ram,0x23003,0x231ed,1,2,2);break;
    case 'overlap_fwd':case 'alias_fwd':scalarCopy(ram,0x23020,0x23027,147,4,4);break;
    case 'overlap_back':case 'alias_back':scalarCopy(ram,0x233f1,0x233ea,147,4,-4);break;
    case 'string_widths':
      scalarCopy(ram,0x23ffd,0x24ffb,3,8,8);
      for(let i=0;i<3;i++)ram.writeUInt16LE(Number(prefix&65535n),0x24105-2*i);
      for(let i=0;i<3;i++)ram.writeBigUInt64LE(prefix,0x21003-8*i);
      ram.writeBigUInt64LE(prefix,0x25031);break;
    case 'bulk':scalarCopy(ram,0x23000,0x24000,8192,1,1);break;
    case 'one':scalarCopy(ram,0x23000,0x24000,1,1,1);break;
  }
  return ram.subarray(0x20000,0x2a000);
}
