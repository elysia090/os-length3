import assert from 'node:assert/strict';
import {instantiate} from '../../../src/engine.mjs';

// Probe the exact direct-launch ABI while choosing our own grant sizes.
// The separate SDK tests use openDirect normally, including cooperative I/O.
export function bootDirect(module,elf,write,resident=false) {
  const owner=instantiate(module,write,{},undefined,undefined,e=>{
    assert.equal(e.sods_source_begin(BigInt(elf.length),0n,0),1);
    for (let n; (n=e.sods_source_length()>>>0); ){
      const at=Number(e.sods_source_offset()),p=e.sods_source_pointer()>>>0;
      assert.ok(p && at>=0 && at+n<=elf.length);
      new Uint8Array(e.memory.buffer,p,n).set(elf.subarray(at,at+n));
      assert.notEqual(e.sods_source_commit(),0);
    }
    const p=e.sods_input(4)>>>0;
    new Uint8Array(e.memory.buffer,p,4).fill(0);
    if(resident)assert.equal(e.sods_resident_entry_enable(),1);
    assert.equal(e.sods_prepare_direct(0n,0),1);
  });
  owner.start({argv:['guest'],env:[],randomBytes:new Uint8Array(16)});
  return owner;
}
