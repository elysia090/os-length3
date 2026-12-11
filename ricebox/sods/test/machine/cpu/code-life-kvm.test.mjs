import assert from 'node:assert/strict';
import test from 'node:test';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,data,observe} from './fixture.mjs';
import {runHardware} from './hardware.mjs';
import {lifeCases,words} from './code-life-cases.mjs';
const create=await openMachine(compiler);
for(const [file,cases] of [['code-life',lifeCases],['watch-pressure',[[0,[2560,17]],[1,[2560,17]]]],['epoch-roll',[[0,[37,73]]]]]){
  test('real x86 and the translated guest: '+file,async()=>{
    const f=fixture(file);
    for(const [name,want] of cases){
      const arg=typeof name==='string'?f.syms[name]:BigInt(name);
      const hw=runHardware(f,arg,'halt',0x18000,0x140),m=create(args(f,arg)),r=await m.run({maxUnits:32768});
      assert.equal(hw.status,'halt');assert.equal(hw.bytes.readBigUInt64LE(0x100),0n,
        String(name)+' unexpected guest exception frame: '+hw.bytes.subarray(0x100).toString('hex'));
      assert.deepEqual(words(hw.data,want.length),want,String(name));assert.equal(r.status,'halt');
      assert.deepEqual(data(m),hw.data,String(name));assert.deepEqual(observe(m,r),hw.regs,String(name));
    }
  });
}
