import type {MappedSpace, MappedStop, TextGrant} from '../../src/mapped.d.mts';
interface LoadSegment extends TextGrant {
  at: bigint; end: bigint; flags: number; bytes: Uint8Array;
}
export type TestSpace = Omit<MappedSpace, 'generation'> & { generation: object };
type Access = Parameters<MappedSpace['permits']>[2];
type Extent = [address: bigint, length: bigint];

// A normal GNU ELF's PT_LOAD segments supply an external OS authority. This
// fixture loader does not decode instructions or simulate CPU state.
export function mappedSpace(elf: Uint8Array) {
  const h=new DataView(elf.buffer,elf.byteOffset,elf.byteLength);
  const entry=h.getBigUint64(24,true),ph=Number(h.getBigUint64(32,true)),loads: LoadSegment[]=[];
  for(let i=0;i<h.getUint16(56,true);i++) {
    const p=ph+i*h.getUint16(54,true);if(h.getUint32(p,true)!==1)continue;
    const at=h.getBigUint64(p+16,true),size=Number(h.getBigUint64(p+32,true)),offset=Number(h.getBigUint64(p+8,true));
    const part: LoadSegment={at,end:at+h.getBigUint64(p+40,true),flags:h.getUint32(p+4,true),bytes:elf.slice(offset,offset+size),
      window(_generation,pc,max){traffic.fetch+=Math.min(max,part.bytes.length-Number(pc-at));return part.bytes.slice(Number(pc-at),Number(pc-at)+max);}
    };loads.push(part);
  }
  const stackBase=Math.ceil(Math.max(...loads.map(p=>Number(p.end)))/65536)*65536,stack=BigInt(stackBase+65536);
  const memory=new WebAssembly.Memory({initial:stackBase/65536+1});
  for(const p of loads)new Uint8Array(memory.buffer).set(p.bytes,Number(p.at));
  const traffic: {read: Extent[]; write: Extent[]; fetch: number; probe: number}={read:[],write:[],fetch:0,probe:0};
  const permits=(at: bigint,n: bigint,mode: Access)=>at>=BigInt(stackBase)&&at+n<=stack||loads.some(p=>at>=p.at&&at+n<=p.end&&Boolean(p.flags&(mode==='read'?4:2)));
  const space: TestSpace={memory,generation:{},find(at){return loads.find(p=>p.flags&1&&at>=p.at&&at<p.at+BigInt(p.bytes.length));},
    permits(at,n,mode){traffic.probe++;return permits(at,n,mode);},
    beginRead(at,n){if(!permits(at,n,'read'))return false;traffic.read.push([at,n]);return true;},
    beginWrite(at,n){if(!permits(at,n,'write'))return false;traffic.write.push([at,n]);return true;}};
  return {space,entry,stack,traffic};
}
export async function complete(stop: MappedStop) {
  const streams: [Uint8Array[],Uint8Array[]]=[[],[]];let slices=0;
  for(let i=0;i<100000;i++) {
    if(stop.kind==='exit')return {status:stop.status,streams,slices};
    if(stop.kind==='timeslice'){slices++;stop=stop.resume();continue;}
    if(stop.kind==='need-code'){stop=await stop.resume();continue;}
    const [fd,p,n]=stop.args;
    if(stop.number===60n){stop=stop.exit(Number(fd&255n));continue;}
    if(stop.number!==1n||![1n,2n].includes(fd))throw new Error('unexpected normal fixture syscall');
    streams[Number(fd)-1].push(stop.memory.copyIn(p,Number(n)));stop=stop.resume(n);
  }
  throw new Error('finite execution limit');
}
