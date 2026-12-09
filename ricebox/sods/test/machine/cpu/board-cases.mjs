// Public board entry, independent of the Wasm's actual port-decode table.
export const profile='ram-uart-pc-v1';
export function board(make,f,label,arg=0,extra={}){
  return make({profile,physicalBits:39,frames:f.ram.length/4096,entry:f.syms[label],ram:f.ram,bootArgument:arg,...extra});
}
// Check the same x86 IN/OUT can hit a real device or stop on a missing bus.
// PCI type-1 normally uses dword config-address; exercise that form, too.
export const unowned=[
  ...[0x1f0,0x1f7,0x3f6,0x177,0xcf8,0xcfc].flatMap(a=>[
    ['boot_read','read_port',a,'unsupported','port','read',1,'-'],
    ['boot_write','write_port',a,'unsupported','port','write',1,'42']]),
  ['boot_pci','pci_cycle',0xcf8,'unsupported','port','write',4,'00000080'],
  ...[0x100000,0xfebf0000].flatMap(a=>[
    ['data_read','read_phys',a,'bus','bus','read',4,'-'],
    ['data_write','write_phys',a,'bus','bus','write',4,'5bc73819']])
];
export async function traffic(make,f,media,input){
  const m=board(make,f,'peripherals',0x20017,{ram:f.ram.subarray(0,0x20000),pageSource:{first:32,count:1}});
  const replies=[];
  const page=(await m.run()).request;replies.push(page.kind);
  if(page.kind!=='physical-page'||page.frame!==32||m.devices.reply({...page,kind:'block-read'},media)||
     !m.devices.reply(page,media))throw Error('page must be real RAM, not a sector or unowned reply');
  const tx=(await m.run()).request;replies.push(tx.kind);
  const rx=m.devices.receiveCredit();
  if(tx.kind!=='uart-tx'||!m.devices.reply(rx,input)||m.devices.reply({...tx,kind:'block-write'},true)||
     !m.devices.reply(tx,true))throw Error('wrong device receipt');
  const echo=(await m.run()).request;replies.push(echo.kind);
  if(echo.kind!=='uart-tx'||!m.devices.reply(echo,true))throw Error('echo did not arrive on COM1');
  const last=await m.run();
  return {m,last,replies,wire:[tx.byte,echo.byte]};
}
