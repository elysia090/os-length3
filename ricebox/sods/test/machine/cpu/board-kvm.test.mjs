import test from 'node:test';import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';import {join} from 'node:path';
import {tmpdir} from 'node:os';import {execFileSync} from 'node:child_process';
import {compiler,fixture} from './fixture.mjs';import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {board,traffic,unowned} from './board-cases.mjs';
const make=await openMachine(compiler),f=fixture('board'),hex=x=>x.toString(16);
const launch=(bin,args)=>execFileSync(bin,args,{encoding:'utf8',timeout:2500,killSignal:'SIGKILL'}).trim().split('\n');
test('actual KVM PIT/PIC, real guest RAM and a private raw PTY carry the same chosen bytes on the selected board',async()=>{
  const d=mkdtempSync(join(tmpdir(),'sods-board-'));
  try{
    const ram=Buffer.from(f.ram),file=join(d,'board.ram');ram[0x20017]=0xcd;writeFileSync(file,ram);
    const [cpu,hw]=launch(process.env.KVM_UART,[file,hex(f.syms.peripherals),'0a','20017',hex(f.syms.board_halt)]);
    const [rip,bx,wire,exits]=cpu.split(' ');assert.equal(exits,'4');assert.deepEqual(hw.split(' '),['1234','5e','5e']);
    const result=await traffic(make,f,ram.subarray(0x20000,0x21000),10);
    assert.equal(result.last.status,'halt');assert.equal(result.last.ip,BigInt('0x'+rip)+1n); // KVM HW breakpoint before HLT
    assert.equal(result.m.readGpr(3),BigInt('0x'+bx));assert.equal(wire,'cd0a');assert.equal(Buffer.from(result.wire).toString('hex'),wire);
    assert.equal(result.m.physical8(0x18004n),0x5e);
  }finally{rmSync(d,{recursive:true,force:true});}
});
test('unhandled real I/O and MMIO on a VM with no block controller: observe first bus exit; never synthesize completion',async()=>{
  const d=mkdtempSync(join(tmpdir(),'sods-board-bus-'));
  try{
    const file=join(d,'ram');writeFileSync(file,f.ram);
    for(const [label,site,addr,status,reason,dir,n,payload] of unowned){
      const lines=launch(process.env.KVM_CORE,[file,hex(f.syms[label]),hex(addr),'unhandled','18000','4']);
      assert.equal(lines[2],reason);assert.equal(lines[3],'00000000');assert.equal(lines[4],[dir,hex(addr),n,payload].join(' '));
      const m=board(make,f,label,addr),r=await m.run();
      assert.equal(r.status,status);assert.equal(r.ip,f.syms[site]);assert.equal(r.request,undefined);
      assert.equal(m.physical8(0x18000n),0);
    }
    for(const [label,arg] of [['data_read',0xa0000],['data_write',0x9ff00],['ram_payload',0x19008]]){
      const lines=launch(process.env.KVM_CORE,[file,hex(f.syms[label]),hex(arg),'halt','18000','4']);
      const m=board(make,f,label,arg),r=await m.run(),regs=lines[0].split(' ').map(x=>BigInt('0x'+x));
      assert.equal(r.status,'halt');assert.equal(lines[2],'halt');assert.equal(r.ip,regs[16]);
      assert.deepEqual(Array.from({length:16},(_,i)=>m.readGpr(i)),regs.slice(0,16));
    }
  }finally{rmSync(d,{recursive:true,force:true});}
});
