// Read-only entry/syscall observer, analogous to the GDB observer. All
// relocations are written by the guest CRT, never by the observer or kernel.
const digest=async b=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',b)),v=>v.toString(16).padStart(2,'0')).join('');
export function processImageObservation(elf) {
  const d=new DataView(elf.buffer,elf.byteOffset,elf.byteLength);
  const u16=at=>d.getUint16(at,true), word=at=>Number(d.getBigUint64(at,true));
  const rows=Array.from({length:u16(56)},(_,i)=>{
    const p=word(32)+56*i;
    return {type:d.getUint32(p,true),flags:d.getUint32(p+4,true),offset:word(p+8),va:word(p+16),file:word(p+32),memory:word(p+40)};
  }), loads=rows.filter(s=>s.type===1&&s.memory), table=rows.find(s=>s.type===2);
  const rels=[];
  if(table) {
    const tags=new Map();
    for(let j=table.offset;j<table.offset+table.file;j+=16) {const tag=word(j);if(!tag)break;tags.set(tag,word(j+8));}
    const v=tags.get(7),n=tags.get(8),ent=tags.get(9),l=loads.find(s=>v>=s.va&&v+n<=s.va+s.file);
    if(n) {
      if(!l||ent!==24||n%24)throw Error('expected original ELF RELA table');
      for(let p=l.offset+v-l.va,j=0;j<n;j+=24) if(d.getBigUint64(p+j+8,true)===8n)
        rels.push([word(p+j),d.getBigInt64(p+j+16,true)]);
    }
  }
  let report,relative;
  function observe(cpu) { return (space,initial)=>{
    const {entry,stack}=initial,bias=entry-BigInt(word(24));
    if(u16(16)===2&&bias!==0n)throw Error('fixed ELF was relocated');
    const q=va=>new DataView(space.memory.buffer).getBigUint64(Number(va),true);
    function read(va,n) {
      if(!space.permits(va,BigInt(n),'read'))throw Error('unreadable initial image');
      return new Uint8Array(space.memory.buffer,Number(va),n);
    }
    function string(va) {
      let n=0;while(n<131072&&read(va+BigInt(n),1)[0])n++;
      if(n===131072)throw Error('unterminated stack string');
      return new TextDecoder('utf-8',{fatal:true}).decode(read(va,n));
    }
    let at=stack;const argc=Number(q(at));at+=8n;
    function strings() {const out=[]; for(;;){const x=q(at);at+=8n;if(!x)return out;out.push(string(x));}}
    const argv=strings(), env=strings(), vals=new Map();
    if(argv.length!==argc)throw Error('initial argc');
    for(;;){const t=Number(q(at)),val=q(at+8n);at+=16n; if(!t)break;vals.set(t,val);}
    const aux={};for(const k of [3,4,5,6,7,9,11,12,13,14,23])aux[k]=Number(vals.get(k)-([3,9].includes(k)?bias:0n));
    const execfn=string(vals.get(31)),randomBytes=read(vals.get(25),16).length;
    const measured=loads.map(s=>{
      const va=bias+BigInt(s.va);
      const rights=at=>(space.permits(at,1n,'read')?'r':'-')+(space.permits(at,1n,'write')?'w':'-')+(space.find(at,space.generation)?'x':'-');
      const permissions=[];
      for(let off=0;off<s.memory;) {
        const at=va+BigInt(off), length=Math.min(s.memory-off,4096-Number(at%4096n)), access=rights(at);
        if(rights(at+BigInt(length-1))!==access)throw Error('inconsistent rights within a sampled page');
        const last=permissions.at(-1);
        if(last?.[2]===access)last[1]+=length;else permissions.push([off,length,access]);
        off+=length;
      }
      const bytes=read(va,s.file),tail=read(va+BigInt(s.file),s.memory-s.file),tailBytes=tail.length;
      const tailNonzero=tail.reduce((n,x)=>n+(x!==0),0);
      // Web Crypto snapshots during these calls, before the guest runs.
      return Promise.all([digest(bytes),digest(tail)]).then(([sourceHash,tailHash])=>
        ({va:s.va,file:s.file,memory:s.memory,permissions,sourceHash,tailBytes,tailHash,tailNonzero}));

    });
    report=Promise.all(measured).then(loads=>({entry:Number(entry-bias),stackAlignment:Number(stack%16n),argv,env,aux,execfn,randomBytes,loads}));
    function relocations(){
      const output=new Uint8Array(rels.length*16), v=new DataView(output.buffer);
      for(const [i,[spot,add]] of rels.entries()) {
        const x=BigInt.asUintN(64,q(bias+BigInt(spot))-bias);
        if(x!==BigInt.asUintN(64,add))throw Error('original guest relocation did not match RELA');
        v.setBigUint64(i*16,BigInt(spot),true);v.setBigUint64(i*16+8,x,true);
      }
      relative=digest(output).then(normalizedHash=>({count:rels.length,normalizedHash}));
    }
    if(!rels.length)relocations();
    function step(s) {
      if(!relative&&s.kind==='syscall'&&s.number===158n&&s.args[0]===0x1002n)relocations();
      if(s.kind==='exit')return s;
      return Object.freeze({...s,resume(...args){const next=s.resume(...args);return next?.then?next.then(step):step(next);}});
    }
    return step(cpu(space,initial));
  };}
  return {observe,async result(){if(!report||!relative)throw Error('guest did not reach image observation point');return {...await report,relative:await relative};}};
}
