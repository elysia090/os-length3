// Copied beside the offline consumer. Only the installed public engine runs;
// this caller supplies the PT_LOAD permissions of its own GNU-linked fixture.
import {openMapped} from 'sods/userspace';
export async function installedMapped(compiler,elf) {
  const cpu=await openMapped(compiler),hdr=new DataView(elf.buffer,elf.byteOffset,elf.byteLength);
  const u16=i=>hdr.getUint16(i,true),u32=i=>hdr.getUint32(i,true),u64=i=>hdr.getBigUint64(i,true);
  const entry=u64(24),ph=Number(u64(32)),loads=[];
  for(let i=0;i<u16(56);i++){
    const p=ph+i*u16(54);if(u32(p)!==1)continue;
    const at=u64(p+16),off=Number(u64(p+8)),size=Number(u64(p+32));
    const part={at,end:at+u64(p+40),flags:u32(p+4),bytes:elf.subarray(off,off+size)};
    part.window=(_epoch,pc,max)=>Uint8Array.from(part.bytes.subarray(Number(pc-at),Number(pc-at)+max));
    loads.push(part);
  }
  const stackBase=Math.ceil(Math.max(...loads.map(p=>Number(p.end)))/65536)*65536,stack=BigInt(stackBase+65536);
  const memory=new WebAssembly.Memory({initial:stackBase/65536+1}),ram=new Uint8Array(memory.buffer);
  for(const part of loads)ram.set(part.bytes,Number(part.at));
  const permits=(pc,n,mode)=>(
    pc>=BigInt(stackBase)&&pc+n<=stack ||
    loads.some(p=>pc>=p.at&&pc+n<=p.end&&!!(p.flags&(mode==='read'?4:2)))
  );
  const space={generation:{},memory,find(pc){return loads.find(p=>p.flags&1&&pc>=p.at&&pc<p.at+BigInt(p.bytes.length));},
    permits,beginRead:(pc,n)=>permits(pc,n,'read'),beginWrite:(pc,n)=>permits(pc,n,'write')};
  const streams=[[],[]];let stop=cpu(space,{entry,stack});
  for(;;){
    if(stop.kind==='need-code'){stop=await stop.resume();continue;}
    if(stop.kind==='timeslice'){stop=stop.resume();continue;}
    if(stop.kind==='exit')return {status:stop.status,stdout:Buffer.concat(streams[0]).toString('hex'),stderr:Buffer.concat(streams[1]).toString('hex')};
    const [fd,ptr,n]=stop.args;
    if(stop.number===60n)stop=stop.exit(Number(fd&255n));
    else if(stop.number===1n&&(fd===1n||fd===2n)){streams[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(ptr,Number(n))));stop=stop.resume(n);}
    else throw Error('unexpected installed mapped guest syscall');
  }
}
