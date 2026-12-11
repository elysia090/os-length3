// AMD64 Linux rt_sigframe, ucontext and the legacy 512-byte FX register
// image. This CPU does not advertise XSAVE/AVX or x87 arithmetic. The 16
// supported XMM registers and MXCSR have concrete Linux-format frame bytes.
import type {MappedContext} from '../../../sods/userspace.mjs';
import type {MappedUserMemory} from '../mapped-vm.ts';
import {E,FsError} from '../fs.ts';
import type {AltStack,SigAction,SigInfo} from '../parts.ts';
import {SA} from '../signal-queue.ts';
import {unblockable} from '../signal-options.ts';

const UC=8, MC=UC+40, MASK=UC+296, INFO=UC+304, FRAME=INFO+128, FX=512;
const REG=[8,9,10,11,12,13,14,15,7,6,5,3,2,0,1,4];
const U32=1n<<32n, USER_FLAGS=0x50dd5n;
function address(va:bigint,n:number):number {
  if(va<0n||va+BigInt(n)>U32)throw new FsError(E.FAULT);
  return Number(va);
}
export const onUserAlt=(s:AltStack,sp:bigint)=>s.size!==0n&&sp>s.sp&&sp<=s.sp+s.size;
export function signalFrame(mem:MappedUserMemory,state:MappedContext,alt:AltStack,mask:bigint,a:SigAction,info:SigInfo):MappedContext {
  if(!(a.flags&SA.RESTORER)||!a.restorer)throw new FsError(E.FAULT);
  const oldSP=state.gpr[4]!,on=onUserAlt(alt,oldSP);
  const alternate=!!(a.flags&SA.ONSTACK)&&!!alt.size&&!on;
  // Preserve the red zone on the interrupted stack, including a nested handler.
  const top=alternate ? alt.sp+alt.size : oldSP-128n;
  const fp=(top-BigInt(FX))&~63n,sp=((fp-BigInt(FRAME))&~15n)-8n;
  if((alternate||on)&&sp<alt.sp)throw new FsError(E.FAULT);
  const base=address(sp,Number(fp+BigInt(FX)-sp));
  const bytes=new Uint8Array(Number(fp+BigInt(FX)-sp)),v=new DataView(bytes.buffer),f=Number(fp-sp);
  if(mem.prefix(base,bytes.length,'write')!==bytes.length)throw new FsError(E.FAULT);
  const put=(offset:number,x:bigint)=>v.setBigUint64(offset,x,true);
  put(0,a.restorer);put(UC,6n); // UC_SIGCONTEXT_SS | UC_STRICT_RESTORE_SS, no UC_FP_XSTATE
  put(UC+16,alt.sp);v.setUint32(UC+24,!alt.size?2:on?1:alt.flags>>>0,true);put(UC+32,alt.size);
  REG.forEach((r,i)=>put(MC+8*i,state.gpr[r]!));
  put(MC+128,state.pc);put(MC+136,state.rflags);v.setUint16(MC+144,0x33,true);v.setUint16(MC+150,0x2b,true);
  put(MC+168,mask);put(MC+184,fp);put(MASK,mask);
  if(a.flags&SA.SIGINFO) {
    v.setInt32(INFO,info.signo,true);v.setInt32(INFO+4,info.errno??0,true);v.setInt32(INFO+8,info.code,true);
    v.setInt32(INFO+16,info.pid??0,true);v.setUint32(INFO+20,info.uid??0,true);
    if(info.value!==undefined)put(INFO+24,BigInt(info.value));
  }
  v.setUint16(f,0x37f,true);v.setUint32(f+24,state.mxcsr,true);v.setUint32(f+28,0xffff,true);
  state.xmm.forEach((x,i)=>put(f+160+8*i,x));
  mem.copyOut(base,bytes);
  const gpr=[...state.gpr];gpr[0]=0n;gpr[4]=sp;gpr[7]=BigInt(info.signo);gpr[6]=sp+BigInt(INFO);gpr[2]=sp+BigInt(UC);
  return {...state,pc:a.handler,rflags:state.rflags&~0x10500n,gpr,mxcsr:0x1f80,xmm:Array<bigint>(32).fill(0n)};
}
export function returnSignalFrame(mem:MappedUserMemory,state:MappedContext) {
  const base=address(state.gpr[4]!-8n,FRAME),bytes=mem.copyIn(base,FRAME),v=new DataView(bytes.buffer,bytes.byteOffset,bytes.length);
  const get=(off:number)=>v.getBigUint64(off,true);
  if((get(UC)&1n)||v.getUint16(MC+144,true)!==0x33||v.getUint16(MC+150,true)!==0x2b)throw new FsError(E.FAULT);
  const gpr=[...state.gpr];REG.forEach((r,i)=>gpr[r]=get(MC+8*i));
  const pc=get(MC+128),rflags=(state.rflags&~USER_FLAGS)|(get(MC+136)&USER_FLAGS);
  const fp=get(MC+184),xmm=Array<bigint>(32).fill(0n);let mxcsr=0x1f80;
  if(fp) {
    const fx=mem.copyIn(address(fp,FX),FX),d=new DataView(fx.buffer,fx.byteOffset,fx.length);
    mxcsr=d.getUint32(24,true);if(mxcsr&~0xffff)throw new FsError(E.FAULT);
    for(let i=0;i<32;i++)xmm[i]=d.getBigUint64(160+i*8,true);
  }
  const alt={sp:get(UC+16),flags:v.getUint32(UC+24,true),size:get(UC+32)};
  if(pc>=U32||gpr[4]!>=U32)throw new FsError(E.FAULT);
  return {state:{...state,gpr,pc,rflags,xmm,mxcsr},mask:get(MASK)&~unblockable,alt};
}
