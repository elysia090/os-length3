// Test observer. It does not set FS, initialize a byte, choose an instruction
// result, or put a host address into the process. The original program does
// the setup; the observer samples only its ELF-defined static TLS region.
export function tlsObservation(elf) {
  const v=new DataView(elf.buffer,elf.byteOffset,elf.byteLength), table=Number(v.getBigUint64(32,true)), rows=v.getUint16(56,true);
  const n64=at=>Number(v.getBigUint64(at,true));
  let template,distance;
  for(let i=0;i<rows;i++){
    const p=table+i*56;if(v.getUint32(p,true)!==7)continue;
    if(template)throw Error('duplicate PT_TLS');
    const offset=n64(p+8), va=n64(p+16), file=n64(p+32), mem=n64(p+40), align=n64(p+48)||1;
    if(!mem||mem>65536||file>mem||offset+file>elf.length||!Number.isInteger(Math.log2(align)))throw Error('unbounded PT_TLS');
    template=new Uint8Array(mem);template.set(elf.subarray(offset,offset+file));distance=mem+((-mem-va)&(align-1));
  }
  if(!template)throw Error('missing PT_TLS');
  const info={fsSets:0,initialBytes:null,firstReads:[],firstWrites:[],changed:false}, seen=[new Set(),new Set()];
  function observe(cpu) {
    return (space,options)=>{
      let low=null, running=false;
      const intercept=(write,va,n)=>{
        const okay=(write?space.beginWrite:space.beginRead)(va,n);
        if(okay&&running&&low!==null) {
          const off=Number(va-low),first=Math.max(0,off),last=Math.min(template.length,off+Number(n));
          if(first<last&&!seen[+write].has(first)&&seen[+write].size<24) {
            seen[+write].add(first);(write?info.firstWrites:info.firstReads).push(first);
          }
        }
        return okay;
      };
      const span=Object.freeze({...space,get generation(){return space.generation;},beginRead:(p,n)=>intercept(false,p,n),beginWrite:(p,n)=>intercept(true,p,n)});
      function after(s) {
        running=false;
        if (low!==null&&!info.changed) {
          const bytes=new Uint8Array(space.memory.buffer,Number(low),template.length);
          if(bytes.some((x,i)=>x!==template[i]))info.changed=true;
        }
        if(s.kind==='syscall' && s.number===158n && s.args[0]===0x1002n) {
          ++info.fsSets;low=s.args[1]-BigInt(distance);
          const bytes=s.memory.copyIn(low,template.length);
          if(!bytes.every((x,i)=>template[i]===x))throw Error('guest initial TLS differs from its exact ELF image');
          info.initialBytes=bytes;
        }
        if(s.kind==='exit')return s;
        return Object.freeze({...s,resume(...args){
          running=true;
          try {const next=s.resume(...args);return next?.then ? next.then(after,e=>{running=false;throw e;}) : after(next);}
          catch(e){running=false;throw e;}
        }});
      }
      running=true;return after(cpu(span,options));
    };
  }
  return {observe,async result(){
    const bytes=info.initialBytes;if(!bytes)throw Error('guest did not establish its ELF TLS block');
    const digest=await crypto.subtle.digest('SHA-256',bytes);
    return {initialSha256:[...new Uint8Array(digest)].map(x=>x.toString(16).padStart(2,'0')).join(''),
      size:template.length,distance,fsSets:info.fsSets,reads:info.firstReads,writes:info.firstWrites,changed:info.changed};
  }};
}
