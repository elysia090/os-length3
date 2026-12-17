// Regular-file readiness and interruptible kernel waits. No host file
// descriptor or real host signal is ever supplied to the translated process.
import type {MappedSyscall} from '../../../sods/userspace.mjs';
import type {FdTable} from '../fd.ts';
import {E,FsError} from '../fs.ts';
import type {clocks} from '../clock.ts';
import {unblockable} from '../signal-options.ts';
import type {FileSignals} from './file-signals.ts';
interface PollOwner {readonly fds:FdTable;readonly clocks:ReturnType<typeof clocks>;readonly signals:FileSignals;readonly signal?:AbortSignal;signalMask:bigint}

export async function pollFiles(owner:PollOwner,call:MappedSyscall,ms=Number(BigInt.asIntN(32,call.args[2]!))):Promise<bigint> {
  const [ptr,n]=call.args;
  if (n>BigInt(owner.fds.limit)) throw new FsError(E.INVAL);
  const bytes=Number(n)*8;
  if (bytes && (call.memory.prefix(ptr,bytes,'read')!==bytes || call.memory.prefix(ptr,bytes,'write')!==bytes)) throw new FsError(E.FAULT);
  const entries=bytes ? call.memory.copyIn(ptr,bytes) : new Uint8Array(0), view=new DataView(entries.buffer,entries.byteOffset,entries.byteLength);
  let ready=0;
  for (let i=0;i<bytes;i+=8) {
    const fd=view.getInt32(i,true), events=view.getUint16(i+4,true), d=owner.fds.get(fd);
    if (d && d.kind!=='file' && d.kind!=='dir') throw new FsError(E.OPNOTSUPP);
    const revents=fd<0 ? 0 : !d ? 32 : events & (1|4|64|256);
    view.setUint16(i+6,revents,true); if(revents) ++ready;
  }
  if (!ready && ms) {
    const end=ms<0?Infinity:performance.now()+ms;
    for(;;){
      if(owner.signals.interruptsWait())throw new FsError(E.INTR);
      const left=end-performance.now();if(left<=0)break;
      await owner.signals.wait(ms<0?-1:Math.min(0x7ffffffe,Math.ceil(left)),owner.signal);
    }
  }
  // Only publish each revents short; poll does not own the caller's fd/events.
  owner.signal?.throwIfAborted();
  for(let i=0;i<bytes;i+=8) call.memory.copyOut(ptr+BigInt(i+6),entries.subarray(i+6,i+8));
  return BigInt(ready);
}
// ppoll atomically substitutes a task mask for this wait. A caught signal's
// frame must restore the ORIGINAL mask, even when the signal was already pending.
export async function ppollFiles(owner:PollOwner,call:MappedSyscall) {
  const [, ,when,set,size]=call.args;
  const get=(p:bigint,n:number)=>{if(call.memory.prefix(p,n,'read')!==n)throw new FsError(E.FAULT);
    const a=call.memory.copyIn(p,n);return new DataView(a.buffer,a.byteOffset,a.length);};
  let duration:bigint|undefined;
  if(when){const t=get(when,16),sec=t.getBigInt64(0,true),ns=t.getBigInt64(8,true);
    if(sec<0n||ns<0n||ns>=1000000000n)throw new FsError(E.INVAL);duration=sec*1000000000n+ns;}
  const begin=owner.clocks.read(1)!;
  if(set){if(size!==8n)throw new FsError(E.INVAL);const value=get(set,8).getBigUint64(0,true);
    owner.signals.savedMask=owner.signalMask;owner.signalMask=value&~unblockable;}
  let interrupted=false;
  try {return await pollFiles(owner,call,duration===undefined?-1:Number(duration)/1000000);}
  catch(cause){interrupted=cause instanceof FsError&&cause.errno===E.INTR;throw cause;}
  finally{
    if(!interrupted)owner.signals.restoreMask();
    if(when&&duration!==undefined&&!owner.signal?.aborted){
      const left=duration-(owner.clocks.read(1)!-begin),n=left>0n?left:0n,b=new Uint8Array(16),v=new DataView(b.buffer);
      v.setBigInt64(0,n/1000000000n,true);v.setBigInt64(8,n%1000000000n,true);
      // Linux returns the poll result even if copying remaining time fails.
      if(call.memory.prefix(when,16,'write')===16)call.memory.copyOut(when,b);
    }
  }
}
export function checkedCopyOut(call: MappedSyscall, ptr: bigint, b: Uint8Array) {
  if (call.memory.prefix(ptr,b.length,'write') !== b.length) throw new FsError(E.FAULT);
  call.memory.copyOut(ptr,b);
}
