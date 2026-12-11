/** Owner memory transport. The imported functions never decode guest bytes. */
let bridge;
const signatures=[
  ['fetch',[0x7e,0x7f],0x7f],['copy',[0x7e,0x7f,0x7f,0x7f],0x7f],
  ['probe',[0x7e,0x7e,0x7f],0x7f],['epoch',[],0x7e],['valid',[0x7e,0x7f],0x7f]
];
function uint(n) {const b=[];do{const v=n&127;n=Math.floor(n/128);b.push(v|(n?128:0));}while(n);return b;}
function text(s){const b=new TextEncoder().encode(s);return [...uint(b.length),...b];}
function section(id,bytes){return [id,...uint(bytes.length),...bytes];}
export function memoryBridge() {
  if(!bridge) {
    const types=[...uint(signatures.length)],imports=[...uint(signatures.length)],exports=[...uint(signatures.length)];
    signatures.forEach(([name,args,result],i)=> {
      types.push(0x60,...uint(args.length),...args,1,result);
      imports.push(...text('memory'),...text(name),0,...uint(i));
      exports.push(...text(name),0,...uint(i));
    });
    bridge=new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,...section(1,types),...section(2,imports),...section(7,exports)]));
  }
  return bridge;
}
export const bindingNames=signatures.map(([name])=>name);
export function memoryBindings(space,resident,observe) {
  let previous,epoch=0n;
  const identities=new WeakMap(),pages=[];
  const word=value=>BigInt.asUintN(64,value);
  function generation() {
    const g=space.generation;
    if(!g || typeof g!=='object') throw new TypeError('memory generation must be an object');
    if(g!==previous) {
      if(epoch===0xffffffffffffffffn) throw new RangeError('memory generation capacity');
      epoch++;previous=g;observe('generations',1);
    }
    return g;
  }
  function virtualRange(at,length) {return length>=0n && at+length<=0x10000000000000000n;}
  function physicalRange(at,length) {return at+length<=BigInt(space.memory.buffer.byteLength);}
  return {
    fetch(address,pointer) {
      const at=word(address),g=generation(),grant=space.find(at,g);
      if(!grant || typeof grant.window!=='function') return 0;
      const bytes=grant.window(g,at,1);
      if(space.generation!==g || !(bytes instanceof Uint8Array) || bytes.length!==1) return 0;
      let byPage=identities.get(grant);
      if(!byPage){byPage=new Map();identities.set(grant,byPage);}
      const page=at>>12n;
      let id=byPage.get(page);
      if(id===undefined) {
        if(pages.length>=65535) throw new RangeError('execute grant capacity');
        id=pages.length;pages.push({grant,page});byPage.set(page,id);
      }
      new Uint8Array(resident.buffer,pointer>>>0,1)[0]=bytes[0];
      return id+1;
    },
    copy(address,pointer,length,write) {
      const at=word(address),n=length>>>0;
      if(write!==0&&write!==1) return 0;
      if(!virtualRange(at,BigInt(n))) return 0;
      if(n===0)return 1;
      const begin=write?space.beginWrite:space.beginRead;
      if(!begin.call(space,at,BigInt(n))) return 0;
      // The owner may materialize/grow its memory in begin*. Never reuse a view.
      if(!physicalRange(at,BigInt(n))) return 0;
      const ram=new Uint8Array(space.memory.buffer,Number(at),n);
      const data=new Uint8Array(resident.buffer,pointer>>>0,n);
      if(write)ram.set(data);else data.set(ram);
      return 1;
    },
    probe(address,length,access) {
      const at=word(address),n=word(length);
      return Number((access===1||access===2) && virtualRange(at,n) && space.permits(at,n,access===1?'read':'write'));
    },
    epoch(){generation();return epoch;},
    valid(address,id) {
      const at=word(address),record=pages[id>>>0];
      if(!record || record.page!==at>>12n)return 0;
      const g=generation();observe('rechecks',1);
      const same=space.find(at,g)===record.grant && space.generation===g;
      if(!same)observe('conflicts',1);
      return Number(same);
    }
  };
}
