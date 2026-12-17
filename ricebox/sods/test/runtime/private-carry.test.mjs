import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, openFixed, run} from '../../src/index.mjs';
import {assemble, module} from './support.mjs';

const flags = await assemble('clc; cmc; jnc bad; stc; cmc; jc bad; mov $37,%edi; mov $60,%eax; syscall\nbad: ud2',true);
assert.equal(flags.native.status,37);
const options = {loadBias:0x400000n};
const write = () => assert.fail('unexpected output');
const instance = async image => new WebAssembly.Instance(await image.module(),{io:{write}}).exports;
function launch(e) {
  const pointer = e.strings(2) >>> 0;
  new Uint8Array(e.memory.buffer,pointer,2).set([97,0]);
  new DataView(e.memory.buffer).setUint32(e.lengths.value >>> 0,1,true);
  return e.run(1,0,2,0n,0n);
}

test('a missing or incompatible CMC capability stops before root reads and owner attachment',async()=>{
  for(const load of [open,openFixed]){
    const image=(await load(module))(flags.bytes,options);
    for (const capability of [undefined,()=>0x434d4302]){
      const e=await instance(image), table=e.__indirect_function_table;
      assert.equal(e.sods_cmc_contract(),0x434d4301);
      const slots=table.length, owner=e.sods_owner(), before={...image.work};
      const fail=()=>assert.fail('read or attached before the compatibility check');
      assert.throws(()=>image.connect({...e,sods_cmc_contract:capability,
        sods_root_read:fail, sods_owner:fail, sods_program_connect:fail, sods_learning_enable:fail}),
        /root origin does not match/);
      assert.equal(table.length,slots);
      assert.equal(e.sods_owner(),owner);
      assert.deepEqual(image.work,before);
      const resume=image.connect(e);
      let code=launch(e);
      for(let i=0;i<8 && code===-2;i++)code=await resume();
      assert.equal(code,37);
    }
    for(let i=0;i<2;i++)assert.equal(await run(image,write),37);
  }
});

// The final two passive segments are the actual entry records and source,
// not a scan for opcode-looking bytes inside the ELF or generated Wasm.
function entryRecord(image) {
  const bytes=image.bytes;
  let at=8;
  function uleb() {
    let v=0;
    for(let shift=0;shift<35;shift+=7) {
      const b=bytes[at++];
      v|=(b&127)<<shift;
      if(b<128)return v>>>0;
    }
    assert.fail('invalid section size');
  }
  while(at<bytes.length){
    const id=bytes[at++], size=uleb();
    if(id!==11){at+=size; continue;}
    const end=at+size,count=uleb();
    assert(count>=2);
    for(let i=0;i<count-2;i++){
      const kind=uleb();
      if(kind===2)uleb();
      if(kind!==1){
        assert([0x41,0x23].includes(bytes[at++]));
        uleb();
        assert.equal(bytes[at++],11);
      }
      const length=uleb();
      at+=length;
    }
    assert.equal(uleb(),1);
    const len=uleb(), r=new DataView(bytes.buffer,bytes.byteOffset+at,len);
    at+=len;
    assert.equal(uleb(),1);
    const input=uleb();
    assert.equal(input,image.admission.inputBytes);
    assert.equal(at+input,end);
    assert.equal(r.getUint32(0,true),1);
    assert.equal(r.getUint32(24,true),1);
    const pc=r.getBigUint64(36,true),frontier=r.getBigUint64(28,true);
    const n=r.getUint32(45,true);
    assert.equal(49+n,len);
    return {pc,frontier,bytes:[...new Uint8Array(r.buffer,r.byteOffset+49,n)]};
  }
  assert.fail('missing data section');
}
async function residentCarryRows(image){
  const e=await instance(image);
  assert.equal(e.sods_learning_enable(0),1);
  assert.equal(launch(e),37);
  const rows=[];
  for(;;){
    const n=e.sods_catalog_export() >>> 0;
    if(!n)break;
    const packet=new DataView(e.memory.buffer,e.sods_input_pointer() >>> 0,n);
    const count=packet.getUint32(9,true);
    let at=13;
    for(let i=0;i<count;i++){
      const size=packet.getUint32(at+4,true);
      at+=8;
      const bytes=new Uint8Array(packet.buffer,packet.byteOffset+at,size);
      const length=bytes[0]&15;
      assert.equal(bytes[0]&0xf0,0x40);
      assert.notEqual(bytes[length+1],41);
      assert.notDeepEqual([...bytes.subarray(1,1+length)],[0xf5]);
      if(length===1 && (bytes[1]===0xf8 || bytes[1]===0xf9))rows.push([...bytes]);
      at+=size;
    }
    assert.equal(at,n);
  }
  return rows;
}

test('a leading CLC is static; the first CMC is a frontier and STC remains observable',async()=>{
  for(const load of [open,openFixed]){
    const image=(await load(module))(flags.bytes,options);
    const {pc,frontier,bytes}=entryRecord(image);
    assert.equal(frontier,pc+1n);
    assert.deepEqual(bytes,[0x41,0xf8,36,0]);
    assert.deepEqual(await residentCarryRows(image),[[0x41,0xf9,36,1]]);
  }
});

test('a CMC entry leaves both CLC and STC resident with their original wire tags',async()=>{
  const p=await assemble('cmc; clc; cmc; jnc bad; stc; cmc; jc bad; mov $37,%edi; mov $60,%eax; syscall\nbad: ud2',true);
  assert.equal(p.native.status,37);
  for(const load of [open,openFixed]){
    const image=(await load(module))(p.bytes,options);
    assert.equal(image.entry.starts,0);
    assert.equal(image.entry.frontier,1);
    const rows=await residentCarryRows(image);
    assert.deepEqual(rows,[[0x41,0xf8,36,0],[0x41,0xf9,36,1]]);
  }
});

test('entry discovery leaves CMC at an exact scalar frontier, not an encoded exit',async()=>{
  const p=await assemble('mov $1,%ecx; cmc; mov $37,%edi; mov $60,%eax; syscall',true);
  assert.equal(p.native.status,37);
  for(const load of [open,openFixed]){
    const image=(await load(module))(p.bytes,options);
    assert.equal(image.entry.starts,1);
    assert.equal(image.entry.frontier,1);
    const e=await instance(image);
    const resume=image.connect(e);
    let result=launch(e);
    for(let i=0;i<8 && result===-2;i++)result=await resume();
    assert.equal(result,37);
    for(let i=0;i<2;i++)assert.equal(await run(image,write),37);
  }
});
