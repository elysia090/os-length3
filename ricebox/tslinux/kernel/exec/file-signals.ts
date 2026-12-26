// The mapped file process participates in its actual TSLinux PID namespace.
// No host OS signal or private Sods syscall substitutes for kernel delivery.
import {shownIn,type Cred} from '../cred.ts';
import {E,FsError} from '../fs.ts';
import type {AltStack,SigAction,SigInfo} from '../parts.ts';
import {SA,SI,SIG,Pending,bit,defaultAction,ignoredDisposition,nextPending,peekPending,maySignalProcess} from '../signal-queue.ts';
import {actionOf,installAction,unblockable} from '../signal-options.ts';
import type {PidNs} from '../space.ts';
import {onUserAlt,signalFrame,returnSignalFrame} from './user-signal-frame.ts';
import type {MappedUserMemory} from '../mapped-vm.ts';
import type {MappedContext,MappedStop} from '../../../sods/userspace.mjs';

type Stop=Pick<Extract<MappedStop,{kind:'syscall'|'timeslice'}>,'discard'|'enter'>;
interface Owner {readonly tid:number;readonly pgid:number;readonly sid:number;readonly cred:Cred;readonly actions:Map<number,SigAction>;signalMask:bigint;altstack:AltStack}
const groups=new WeakMap<PidNs,Map<number,FileSignals>>();
const stops=bit(SIG.STOP)|bit(SIG.TSTP)|bit(SIG.TTIN)|bit(SIG.TTOU);
export class FileSignals {
  readonly owner:Owner;
  readonly space:PidNs;
  readonly thread=new Pending();
  readonly process=new Pending();
  readonly #listeners=new Set<()=>void>();
  stopped=false; killed=0; savedMask:bigint|undefined;
  restoreMask(){if(this.savedMask!==undefined){this.owner.signalMask=this.savedMask;this.savedMask=undefined;}}
  constructor(owner:Owner,space:PidNs){this.owner=owner;this.space=space;}
  register() {
    let tasks=groups.get(this.space);
    if(!tasks)groups.set(this.space,tasks=new Map());
    if(tasks.has(this.owner.tid))throw Error('duplicate live file-process PID');
    tasks.set(this.owner.tid,this);
  }
  close(){const tasks=groups.get(this.space);if(tasks?.get(this.owner.tid)===this){tasks.delete(this.owner.tid);if(!tasks.size)groups.delete(this.space);}this.notify();}
  get peers(){return groups.get(this.space)?.size??0;}
  get pending(){return this.thread.mask|this.process.mask;}
  get ready(){return !!(this.killed||this.stopped||(this.pending&~this.owner.signalMask));}
  setAction(sig:number,next:SigAction) {
    installAction(this.owner.actions,sig,next);
    // This process owns both queues. Only discard this signal on an ignored
    // disposition, including blocked instances already collected by Linux.
    if(ignoredDisposition(sig,next.handler))this.drop(bit(sig));
  }
  private drop(mask:bigint){this.thread.drop(mask);this.process.drop(mask);}
  interruptsWait():boolean {
    // A blocked signal may have been queued even with an ignored disposition.
    // ppoll can make it runnable solely by changing its temporary mask. Consume
    // a now-ignored signal without reporting a spurious interruption.
    if(this.killed||this.stopped)return true;
    for(;;){
      const first=peekPending(this.thread,this.process,this.owner.signalMask);
      if(!first)return false;
      const h=actionOf(this.owner,first.sig).handler;
      // Stop at the first actionable signal. Its handler may block the next
      // one; ppoll cannot pre-consume later entries (or the other queue).
      if(!ignoredDisposition(first.sig,h)&&(h||this.owner.tid!==1))return true;
      first.from.take(first.sig);
    }
  }
  notify(){for(const finish of this.#listeners)finish();}
  async wait(ms:number, signal?:AbortSignal):Promise<void>{
    signal?.throwIfAborted();
    if(this.ready&&!this.stopped)return;
    return new Promise<void>((done,reject)=>{
      let timer:ReturnType<typeof setTimeout>|undefined;
      const cleanup=()=>{
        this.#listeners.delete(finish);
        if(timer!==undefined)clearTimeout(timer);
        signal?.removeEventListener('abort',cancel);
      };
      const finish=()=>{cleanup();done();};
      const cancel=()=>{cleanup();reject(signal!.reason);};
      this.#listeners.add(finish);
      signal?.addEventListener('abort',cancel,{once:true});
      if(ms>=0)timer=setTimeout(finish,ms);
    });
  }
  identify(pid:bigint,session:boolean){
    const nr=Number(BigInt.asIntN(32,pid)),p=nr===0?this:groups.get(this.space)?.get(nr);
    if(!p)throw new FsError(E.SRCH);
    return BigInt(session?p.owner.sid:p.owner.pgid);
  }
  send(nr:number,args:readonly bigint[]) {
    const n=(x:bigint)=>Number(BigInt.asIntN(32,x));
    const [a,b,c]=args,tid=n(nr===234?b:a),sig=n(nr===234?c:b);
    if(sig<0||sig>64||(nr!==62&&tid<=0)||(nr===234&&n(a)<=0))throw new FsError(E.INVAL);
    const tasks=groups.get(this.space);
    let targets:FileSignals[]=[];
    if(nr!==62||tid>0){
      const t=tasks?.get(tid);
      if(t&&(nr!==234||n(a)===tid))targets=[t];
    } else {
      const pgid=tid?-tid:this.owner.pgid;
      targets=[...(tasks?.values()??[])].filter(t=>tid===-1 ? t!==this&&t.owner.tid!==1 : t.owner.pgid===pgid);
    }
    if(!targets.length)throw new FsError(E.SRCH);
    const allowed=targets.filter(t=>maySignalProcess(this.owner,t.owner,sig));
    if(!allowed.length)throw new FsError(E.PERM);
    if(sig)for(const t of allowed)this.queue(t,nr,sig);
    return 0n;
  }
  private queue(dest:FileSignals,nr:number,sig:number) {
    const from=this.owner.cred,to=dest.owner.cred;
    const action=actionOf(dest.owner,sig),blocked=!!(bit(sig)&dest.owner.signalMask);
    if(dest.owner.tid===1&&!action.handler&&!blocked)return;
    if(sig===SIG.KILL) {dest.killed=sig;dest.notify();return;}
    if(sig===SIG.CONT){dest.process.drop(stops);dest.thread.drop(stops);dest.stopped=false;dest.notify();}
    if(bit(sig)&stops){dest.process.drop(bit(SIG.CONT));dest.thread.drop(bit(SIG.CONT));}
    if(!blocked&&ignoredDisposition(sig,action.handler))return;
    const info:SigInfo={signo:sig,code:nr===62?SI.USER:SI.TKILL,pid:this.owner.tid,uid:shownIn(to.ns,from.uid)};
    (nr===62?dest.process:dest.thread).add(sig,info);
    if(!blocked)dest.notify();
  }
  async deliver(ticket:Stop,memory:()=>MappedUserMemory,context:()=>MappedContext,normal:()=>MappedStop,
      signal?:AbortSignal):Promise<MappedStop|number>{
    const own=this.owner;
    for(;;) {
      signal?.throwIfAborted();
      if(this.killed){ticket.discard();return this.killed;}
      if(this.stopped){await this.wait(-1,signal);continue;}
      const next=nextPending(this.thread,this.process,own.signalMask);
      if(!next){this.restoreMask();return normal();}
      const {sig,info}=next,a=actionOf(own,sig);
      if(a.handler===1n)continue;
      if(!a.handler) {
        // A blocked signal can appear in PID 1's pending set. If it still
        // has no handler on unblock, same-namespace default termination or
        // stop is ignored; Linux does not retroactively kill its own init.
        if(own.tid===1)continue;
        const what=defaultAction(sig);
        if(what==='ign'||what==='cont')continue;
        if(what==='stop'){this.stopped=true;continue;}
        ticket.discard();return sig; // raw Linux wait status, no core file written by this owner
      }
      let state:MappedContext;
      try {
        const interrupted=context();
        state=signalFrame(memory(),interrupted,own.altstack,this.savedMask??own.signalMask,a,info);
      }
      catch(cause){if(!(cause instanceof FsError)||cause.errno!==E.FAULT)throw cause;ticket.discard();return SIG.SEGV;}
      this.savedMask=undefined;
      if(own.altstack.flags&0x80000000)own.altstack={sp:0n,size:0n,flags:2};
      own.signalMask=(own.signalMask|a.mask|(a.flags&SA.NODEFER?0n:bit(sig)))&~unblockable;
      if(a.flags&SA.RESETHAND)own.actions.delete(sig);
      // From here on the ticket is consumed. Propagate any real failure to
      // enter/run its RX grant; it is not a signal-frame user-copy failure.
      return ticket.enter(state);
    }
  }
  restore(mem:MappedUserMemory,state:MappedContext) {
    const restored=returnSignalFrame(mem,state);
    this.owner.signalMask=restored.mask;
    const {sp,size,flags}=restored.alt;
    // The interrupted stack_t, not the handler's temporary stack, is restored.
    if(!onUserAlt(this.owner.altstack,restored.state.gpr[4]!)){
      if(flags&2)this.owner.altstack={sp:0n,size:0n,flags:2};
      else if(!(flags&~0x80000001)&&size>=2048n)this.owner.altstack={sp,size,flags:flags&0x80000000};
    }
    return restored.state;
  }
}
