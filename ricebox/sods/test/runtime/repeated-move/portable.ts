// Portable on every Wasm runner: ordinary ELF64 bytes, no assembler/ptrace tools.
// The separate Linux oracle traces the very same instruction family on silicon.
import assert from 'node:assert/strict';
import test from 'node:test';
import {instantiate, module as compiler} from '../support.ts';

type Move = {s: number; d: number; width: 1 | 2 | 4; count: number; backward?: boolean};
const text = 0x401000, data = 0x403000, page = 4096;
const le = (n: number) => [n&255, n>>>8&255, n>>>16&255, n>>>24&255];
function fixture({s,d,width,count,backward}: Move) {
  const seed = Uint8Array.from({length:2*page},(_,i)=>(i*37+Math.floor(i/11)+17)&255);
  const head = [0xbe,...le(data+s),0xbf,...le(data+d),0xb9,...le(count),
                backward?0xfd:0xfc];
  const rep = [0xf3,...(width===1?[0xa4]:width===4?[0xa5]:[0x66,0xa5])];
  const tail = [0xfc,0xb8,...le(1),0xbf,...le(1),0xbe,...le(data),0xba,...le(seed.length),
                0x0f,0x05,0xb8,...le(60),0xbf,...le(37),0x0f,0x05];
  const code=Uint8Array.from([...head,...rep,...tail]);
  const elf=new Uint8Array(2*page+seed.length),v=new DataView(elf.buffer);
  const u16=(p: number,n: number)=>v.setUint16(p,n,true),u32=(p: number,n: number)=>v.setUint32(p,n,true);
  const u64=(p: number,n: number)=>v.setBigUint64(p,BigInt(n),true);
  elf.set([0x7f,69,76,70,2,1,1]);
  u16(16,2);u16(18,62);u32(20,1);u64(24,text);u64(32,64);
  u16(52,64);u16(54,56);u16(56,2);
  for(const [i,offset,address,flags,len] of [[0,page,text,5,code.length],
                                             [1,2*page,data,6,seed.length]]){
    const p=64+56*i;u32(p,1);u32(p+4,flags);u64(p+8,offset);u64(p+16,address);
    u64(p+24,address);u64(p+32,len);u64(p+40,len);u64(p+48,page);
  }
  elf.set(code,page);elf.set(seed,2*page);
  return {elf,seed,entry:text+head.length,next:text+head.length+rep.length};
}

test('bounded REP MOVS matches sequential whole-element snapshots without per-element preparation', ()=>{
  for(const p of [
    {s:80,d:85,width:4,count:256}, {s:2000,d:1995,width:4,count:256,backward:true},
    {s:80,d:81,width:4,count:40}, {s:3000,d:2999,width:4,count:40,backward:true},
    {s:96,d:92,width:4,count:40}, {s:96,d:400,width:4,count:40},
    {s:80,d:page+80,width:4,count:40}, {s:page+80,d:80,width:4,count:40},
  ] satisfies Move[]){
    const {elf,seed,entry,next}=fixture(p);
    const out: Buffer[]=[];
    const r=instantiate(compiler,(fd,chunk)=>{assert.equal(fd,1);out.push(Buffer.from(chunk));return chunk.length;});
    r.load(elf);
    for(let i=0;r.context().pc!==BigInt(entry);i++){assert.ok(i<10);assert.equal(r.run(1).code,0);}
    const boot=r.work(), initial=r.context(), sign=('backward' in p && p.backward)?-1:1;
    assert.equal(r.run(0).code,0);assert.deepEqual(r.context(),initial);assert.deepEqual(r.work(),boot);
    let done=0;
    for(const n of [3,p.count-3]){
      assert.equal(r.run(n).code,0);
      for(let i=0;i<n;i++,done++){
        const a=p.s+sign*done*p.width,b=p.d+sign*done*p.width;
        const saved=seed.slice(a,a+p.width);seed.set(saved,b);
      }
      const x=r.context(), w=r.work();
      assert.equal(x.pc, BigInt(done===p.count ? next : entry));
      assert.equal(x.gpr[1],BigInt(p.count-done));
      assert.equal(x.gpr[6],BigInt(data+p.s+sign*done*p.width));
      assert.equal(x.gpr[7],BigInt(data+p.d+sign*done*p.width));
      assert.equal(x.rflags,initial.rflags);
      assert.equal(w.units-boot.units,BigInt(done));
      assert.equal(w.retired-boot.retired,done===p.count?1n:0n);
      // Only one resident preparation per caller slice, even for distance < width.
      assert.ok(w.placementHits-boot.placementHits<=1n);
    }
    const ended=r.run(100);assert.equal(ended.code,1);assert.equal(ended.exit,37);
    assert.deepEqual(Buffer.concat(out),Buffer.from(seed));
  }
});
