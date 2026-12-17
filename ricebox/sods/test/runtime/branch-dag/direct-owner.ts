import assert from 'node:assert/strict';
import {instantiate} from '../../../src/sdk/engine.ts';
import type {OutputSink} from '../../../src/sdk/contracts.ts';

// Probe the Direct owner before peer binding so the finite-grant tests can
// drive its own preparation. Public SDK tests also install the real peer.
// The separate SDK tests use openDirect normally, including cooperative I/O.
export function bootDirect(module: WebAssembly.Module,elf: Uint8Array,write: OutputSink) {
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
    assert(typeof e.sods_prepare_direct_v1==='function','expected the Direct input export');
    assert.equal(e.sods_prepare_direct_v1(0n,0),1);
  });
  owner.start({argv:['guest'],env:[],randomBytes:new Uint8Array(16)});
  return owner;
}
