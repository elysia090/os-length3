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
    // Counts, the starts left out, then rows: address, flag, length, record.
    const rows=[];
    let row=28+8*r.getUint32(24,true);
    for(let i=0;i<r.getUint32(0,true);i++){
      const n=r.getUint32(row+9,true);
      rows.push([...new Uint8Array(r.buffer,r.byteOffset+row+13,n)]);
      row+=13+n;
    }
    assert.equal(row,len);
    return rows;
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
      // A record is a marked length and the instruction's own bytes.
      assert.equal(bytes[0],0x50|size-1);
      if(size===2 && [0xf5,0xf8,0xf9].includes(bytes[1]))rows.push(bytes[1]);
      at+=size;
    }
    assert.equal(at,n);
  }
  return rows;
}

test('CLC, CMC and STC travel as their own bytes, from the entry or when first run',async()=>{
  for(const load of [open,openFixed]){
    const image=(await load(module))(flags.bytes,options);
    const flagOnly=rows=>rows.filter(r=>r.length===2 && [0xf5,0xf8,0xf9].includes(r[1]));
    assert.deepEqual(flagOnly(entryRecord(image)),[[0x51,0xf8],[0x51,0xf5],[0x51,0xf9],[0x51,0xf5]]);
    // The entry code runs CLC and STC. CMC runs one at a time, and is learned.
    assert.deepEqual(await residentCarryRows(image),[0xf5,0xf5]);
    for(let i=0;i<2;i++)assert.equal(await run(image,write),37);
  }
});

test('a program that starts with CMC reaches the same exit from every owner',async()=>{
  for(const body of ['cmc; clc; cmc; jnc bad; stc; cmc; jc bad; mov $37,%edi; mov $60,%eax; syscall\nbad: ud2',
    'mov $1,%ecx; cmc; mov $37,%edi; mov $60,%eax; syscall']){
    const p=await assemble(body,true);
    assert.equal(p.native.status,37);
    for(const load of [open,openFixed]){
      const image=(await load(module))(p.bytes,options);
      assert.equal(image.entry.frontier,0);
      const e=await instance(image);
      const resume=image.connect(e);
      let result=launch(e);
      for(let i=0;i<8 && result===-2;i++)result=await resume();
      assert.equal(result,37);
      for(let i=0;i<2;i++)assert.equal(await run(image,write),37);
    }
  }
});
