import {readFileSync,mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {openMachine} from '../../../src/machine/cpu/index.mjs';

export const compiler=readFileSync(process.env.MACHINE_CPU), PHYS_BITS=39, OBS=0x60000;
export function sample(source='entry.S',defines=[]){
 const here=fileURLToPath(new URL(source,import.meta.url));
 const path=mkdtempSync(join(tmpdir(),'kernel-entry-'));try{
  const o=join(path,'kernel.o'),e=join(path,'kernel'),bin=join(path,'kernel.bin');
  execFileSync('as',['--64',...defines.flatMap(d=>['--defsym',d]),'-o',o,here]);execFileSync('ld',['-m','elf_x86_64','--build-id=none','-Ttext','0x100000','-e','_start','-o',e,o]);
  execFileSync('objcopy',['-Obinary','-j','.text',e,bin]);const code=readFileSync(bin);
  const syms=Object.fromEntries(execFileSync('nm',['-n',e],{encoding:'utf8'}).trim().split('\n').map(s=>s.split(/\s+/)).filter(a=>a.length===3).map(([x,,k])=>[k,BigInt('0x'+x)]));
  const at=5*512,n=(code.length+15)&~15,image=Buffer.alloc(at+n+17);
  image.fill(0xd6,0,0x1f1);image[0x1f1]=0; // protocol-defined default of four setup sectors
  image.writeUInt32LE(n/16,0x1f4);image.writeUInt16LE(0xaa55,0x1fe);
  image[0x200]=0xeb;image[0x201]=0x6a;image.write('HdrS',0x202,'ascii');image.writeUInt16LE(0x20f,0x206);
  image[0x211]=1;image.writeUInt32LE(0x100000,0x214);image.writeUInt32LE(0x7fffffff,0x22c);
  image.writeUInt32LE(4096,0x230);image[0x234]=1;image.writeUInt16LE(1,0x236);image.writeUInt32LE(2047,0x238);
  image.writeBigUInt64LE(0x100000n,0x258);image.writeUInt32LE(0x20000,0x260);
  image.fill(0xe3,0x26c,at);code.copy(image,at);image.fill(0xa7,at+n);
  return {image,syms,n,at};
 }finally{rmSync(path,{recursive:true,force:true});}
}
export const input=(image,initrd=Buffer.from([84,15,222,253,0]),commandLine=Buffer.from('Nop! guest'))=>({image,initrd,commandLine});
export async function make(inputs,frames=1024){
 const create=await openMachine(compiler);return create({profile:'ram-uart-pc-v1',frames,physicalBits:PHYS_BITS,linux:inputs});
}
export const read=(m,a,n)=>Buffer.from(Array.from({length:n},(_,i)=>m.physical8(BigInt(a+i))));
export const state=m=>[...Array.from({length:8},(_,i)=>m.readGpr(i)),m.readFlags(),m.control(0),m.control(2),m.control(3),m.control(4),m.control(8),m.segment(1,0),m.segment(3,0),m.segment(2,0),m.table(0,0),m.table(0,1),m.table(1,0),m.table(1,1)];
// Build the oracle's RAM independently of the production Wasm. Use the
// upstream boot protocol fields, never the Sods machine's RAM or registers.
export function hardwareRAM(inputs,frames){
 const {image,commandLine,initrd}=inputs,base=Number(image.readBigUInt64LE(0x258))||image.readUInt32LE(0x214);
 const ram=Buffer.alloc(frames*4096),bp=0x9000,cmd=0x20000;
 image.copy(ram,bp+0x1f1,0x1f1,0x202+image[0x201]);
 ram[bp+0x210]=255;ram[bp+0x211]&=1;ram.writeUInt32LE(0,bp+0x208);ram.writeUInt32LE(0,bp+0x224);
 ram.writeBigUInt64LE(0n,bp+0x240);ram.writeBigUInt64LE(0n,bp+0x250);
 ram.writeUInt32LE(base,bp+0x214);ram.writeUInt32LE(cmd,bp+0x228);
 const rd=initrd.length?Math.floor((Math.min(ram.length,image.readUInt32LE(0x22c)+1)-initrd.length)/4096)*4096:0;
 ram.writeUInt32LE(rd,bp+0x218);ram.writeUInt32LE(initrd.length,bp+0x21c);
 const top=ram.length;ram[bp+0x1e8]=3;
 for(const [i,[start,end,type]] of [[0,0xa0000,1],[0xa0000,0x100000,2],[0x100000,top,1]].entries()){
  const p=bp+0x2d0+i*20;ram.writeBigUInt64LE(BigInt(start),p);ram.writeBigUInt64LE(BigInt(end-start),p+8);ram.writeUInt32LE(type,p+16);
 }
 ram.writeBigUInt64LE(0x00cf9b000000ffffn,0x7010);ram.writeBigUInt64LE(0x00cf93000000ffffn,0x7018);
 const start=((image[0x1f1]||4)+1)*512;image.copy(ram,base,start,start+image.readUInt32LE(0x1f4)*16);
 commandLine.copy(ram,cmd);initrd.copy(ram,rd);return {ram,base};
}
export function real(inputs,frames,mode,args){
 const {ram,base}=hardwareRAM(inputs,frames),dir=mkdtempSync(join(tmpdir(),'kvm-kernel-entry-'));
 try{const path=join(dir,'ram');writeFileSync(path,ram);
  return execFileSync(process.env.KVM_ENTRY,[path,base.toString(16),mode,...args.map(n=>n.toString(16))],{timeout:5000,encoding:'utf8',maxBuffer:1024*1024}).trim().split('\n');
 }finally{rmSync(dir,{recursive:true,force:true});}
}
export async function runImage(k){
 const m=await make(input(k.image)),window=await m.run({untilInterruptible:true});
 if(window.status==='interrupt-window'){
   m.setIrqLine(1,true);m.setIrqLine(1,false);
 }
 const windowState=state(m);const r=window.status==='interrupt-window'?await m.run():window;
 return {m,window,windowState,r,observed:read(m,OBS,160)};
}
