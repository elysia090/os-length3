import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';import {join} from 'node:path';import {fileURLToPath} from 'node:url';
export const compiler=readFileSync(process.env.MACHINE_CPU);
export const entry=0x10000n,frames=256;
export function fixture(name){
  const dir=mkdtempSync(join(tmpdir(),'sods-core-program-'));
  try{
    const source=fileURLToPath(new URL('./'+name+'.S',import.meta.url));
    const obj=join(dir,'p.o'),elf=join(dir,'p.elf'),bin=join(dir,'p.bin');
    execFileSync('as',['--64','-o',obj,source]);
    execFileSync('ld',['-m','elf_x86_64','--build-id=none','-Ttext','0x10000','-e','_start','-o',elf,obj]);
    execFileSync('objcopy',['-Obinary','-j','.text',elf,bin]);const program=readFileSync(bin);
    const syms=Object.fromEntries(execFileSync('nm',['-n',elf],{encoding:'utf8'}).trim().split('\n').map(l=>l.split(/\s+/)).filter(a=>a.length===3).map(([x,,k])=>[k,BigInt('0x'+x)]));
    const ram=Buffer.alloc((name==='watch-pressure'?384:frames)*4096),q=(a,v)=>ram.writeBigUInt64LE(BigInt(v),a);
    for(const [a,x] of [[0x1000,0x2007],[0x2000,0x3007],[0x3000,0x4007]])q(a,x);
    for(let i=0;i<256;i++)q(0x4000+8*i,i*4096+7);
    q(0x14008,0x00cf9b000000ffffn);q(0x14010,0x00cf93000000ffffn);
    q(0x19008,0x9e3bf48720a1c65dn);q(0x1a008,0x7128aa63c5f3104bn);
    if(name==='paging'){
      q(0x5820,0x3001);q(0x5828,0x6001);
      q(0x5a20,0x3001);q(0x5a20+24,0x6003); // a present reserved PDPTE not selected by the next access
      q(0x6000,0x7007);q(0x9000,0xa007);
      q(0x7008,0x18007);q(0x7010,0x19007);q(0xa010,0x1a007);
      q(0x7018,0x800000000001a007n);
      ram.writeUInt32LE(0x21a04e15,0x19000);ram.writeUInt32LE(0x5067a9c1,0x1a000);
      ram.writeUInt32LE(0xc007,0xb000);
      for(let i=0;i<256;i++)ram.writeUInt32LE(i*4096+(i===0x1b?5:7),0xc000+4*i);
    }
    const gates=name==='faults'?[[6,'ud_handler'],[13,'gp_handler']]:
                name==='paging'?[[13,'gp_handler'],[14,'pf_handler']]:[];
    for(const [vector,label] of gates){
      const ip=syms[label];q(0x15000+8*vector,(ip&65535n)|(8n<<16n)|(0x8en<<40n)|((ip>>16n)<<48n));
    }
    if(name==='retirement'){
      // Several identity-mapped pages, deliberate holes, an ordinary RO page,
      // and a physical alias. No machine internals supply the expected output.
      for(let i=0x20000;i<0x30000;i++)ram[i]=(i*91+(i>>>4)*29+(i>>>12)*53+0x37)&255;
      for(const i of [0x22,0x2a,0x2e])q(0x4000+8*i,0);
      q(0x4000+8*0x2b,0x23003);q(0x4000+8*0x26,0x26001);q(0x4000+8*0x27,0x23003);q(0x4000+8*0x2c,0xe00003);
      Buffer.from([0xb8,42,0,0,0,0xb9]).copy(ram,0x2dffa);
      for(const [v,label] of [[13,'gp64'],[14,'pf64']]){
        const x=syms[label];q(0x15000+v*16,(x&65535n)|(24n<<16n)|(0x8en<<40n)|(((x>>16n)&65535n)<<48n));
        q(0x15008+v*16,x>>32n);
      }
    }
    if(name==='ring-rights'){
      q(0x1b004,0x1d000);
      for(const [v,handler] of [[6,'ud64'],[12,'ss64'],[13,'gp64']]){
        const x=syms[handler];q(0x15000+16*v,(x&65535n)|(24n<<16n)|(0x8en<<40n)|(((x>>16n)&65535n)<<48n));
        q(0x15008+16*v,x>>32n);
      }
    }
    program.copy(ram,Number(entry));
    if(name==='code-life'){
      for(const [v,label] of [[6,'life_ud'],[13,'life_gp'],[14,'life_pf']]){
        const x=syms[label];q(0x17000+16*v,(x&65535n)|(24n<<16n)|(0x8en<<40n)|(((x>>16n)&65535n)<<48n));
        q(0x17008+16*v,x>>32n);
      }
    }
    return {ram,syms,program};
  }finally{rmSync(dir,{recursive:true,force:true});}
}
export const args=(f,bootArgument=0,physicalBits=39)=>({frames:f.ram.length/4096,physicalBits,ram:f.ram,entry,bootArgument:Number(bootArgument)});
export function observe(m,r){
  return [...Array.from({length:16},(_,i)=>m.readGpr(i)),r.ip,m.readFlags(),
    ...[0,2,3,4,8].map(i=>m.control(i)),m.segment(1,0),BigInt(m.mode()===64),
    m.table(0,0),m.table(0,1),m.table(1,0),m.table(1,1),m.segment(4,1)];
}
export const data=(m,length=64)=>Buffer.from(Array.from({length},(_,i)=>m.physical8(0x18000n+BigInt(i))));
export function checkTransition(m,r){
  assert.equal(r.status,'halt');assert.equal(m.mode(),64);assert.equal(m.segment(1,0),0x18n);
  assert.equal(m.control(0),0x80010011n);assert.equal(m.control(3),0x1000n);
  assert.equal(m.control(4),0x20n);assert.equal(m.control(8),0xd00n);
  assert.equal(m.readGpr(11),0x9e3bf48720a1c65dn);assert.equal(m.readGpr(12),1n<<63n);
  assert.equal(m.readGpr(13)&0x8d5n,0x894n);assert.equal(m.readGpr(14)&0x8d5n,0x95n);
  assert.equal(m.readGpr(4),0x1e000n);
}
