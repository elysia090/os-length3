// Source-linked, explicitly static or dynamic. TSLinux owns the stack, original
// ELF bytes, VFS, FD table, TLS-related syscalls and mappings. The guest
// performs its own relocations and initializes its actual PT_TLS block.
import type {MappedCodeReady, MappedCpu, MappedContext, MappedStop, MappedSyscall} from '../sods/userspace.mjs';
import {fileSyscall, type FileOwner} from './file-process.ts';
import {MAY, ROOT, may, shownIn, type Cred} from './kernel/cred.ts';
import type {FdTable} from './kernel/fd.ts';
import {Dir, E, FsError, walk, type Place, type Vfs} from './kernel/fs.ts';
import {planDynamicExec, planStaticMappedExec} from './kernel/exec/dynamic-plan.ts';
import type {MappedLibraries} from './kernel/mapped-libraries.ts';
import type {ExecutableSource} from './kernel/executable-source.ts';
import {elfObjects} from './kernel/exec/elf-object.ts';
import {captureExecPermissions, execIdentity} from './kernel/exec/identity.ts';
import {loadRegions} from './kernel/exec/load-regions.ts';
import {mappedStack, WASM_PAGE} from './kernel/exec/stack.ts';
import {MAPPED_VM_LIMIT, MappedVm} from './kernel/mapped-vm.ts';
import type {Space} from './kernel/mount.ts';
import {ReadLifetimeError} from './kernel/read-lifetime.ts';
import {Fs, PidNs, Uts, number, unameBytes} from './kernel/space.ts';
import {limitAt,resourceLimits,setLimit} from './kernel/resource-limits.ts';
import {pollFiles,ppollFiles,checkedCopyOut} from './kernel/exec/file-poll.ts';
import {FileSignals} from './kernel/exec/file-signals.ts';
import {MappedTaskStops} from './kernel/exec/mapped-task-stop.ts';
import {SIG} from './kernel/signal-queue.ts';
import {threadFs} from './kernel/thread-fs.ts';
import {regularPathCall} from './kernel/regular-path.ts';
import {retireRobustList} from './kernel/robust-list.ts';
import {actionOf,changeMask,readAction,writeAction} from './kernel/signal-options.ts';
import type {AltStack, SigAction} from './kernel/parts.ts';
import {clocks} from './kernel/clock.ts';
import {randomBytes} from './kernel/flow.ts';

interface ProcessInput {
  readonly vfs: Vfs; readonly mnt: Space; readonly fds: FdTable; readonly cred?: Cred;
  readonly pids?: PidNs; // optional common root namespace for concurrently running file processes
  readonly path: string; readonly argv: readonly string[]; readonly env?: readonly string[];
  readonly cwd?: string;
  readonly signal?: AbortSignal;
  /** Maximum guest work in one CPU turn. A host operation is not paid again on resume. */
  readonly budget?: number;
}
/** Only a source-linked launch may enter here. Even an empty DSO catalogue
 * must be deliberately issued by the same VFS that owns the initial objects. */
export interface MappedFileInput extends ProcessInput {
  readonly sources: {
    readonly main: ExecutableSource;
    readonly interpreter: ExecutableSource;
    readonly libraries: MappedLibraries;
    readonly preparedCode?: never;
  };
}
export interface StaticMappedFileInput extends ProcessInput {
  readonly source:ExecutableSource;
  /** Optional ELF-aligned static PIE load bias. A fixed ET_EXEC cannot be relocated. */
  readonly loadBias?:number;
}
class FileProcess implements FileOwner {
  readonly kernel;
  readonly ns; readonly fs; readonly fds; readonly tid; readonly pgid; readonly sid;
  readonly clocks = clocks();
  readonly limits=resourceLimits();
  readonly signals:FileSignals;
  readonly signal?:AbortSignal;
  readonly actions = new Map<number,SigAction>();
  signalMask = 0n;
  altstack:AltStack = {sp:0n,size:0n,flags:2};
  readonly call = null; readonly own = this; readonly noNewPrivs = true;
  clearTid = 0n; robustHead = 0n; cred: Cred;
  state: 'live' | 'zombie' = 'live';
  memory: ReturnType<typeof MappedVm.allocate> | null = null;
  get root() { return this.fs.root; }
  constructor({vfs, mnt, fds, cred = ROOT, pids = new PidNs(null,cred.ns), cwd, signal}: ProcessInput) {
    if (vfs.mount.space !== mnt) throw new TypeError('process mount namespace does not own the executable tree');
    if (pids.parent || pids.owner!==cred.ns || pids.ended) throw new TypeError('unsupported file-process PID namespace');
    this.signal=signal && AbortSignal.any([signal]);
    this.signal?.throwIfAborted();
    const root=vfs.who.root;
    let pwd:Place=root;
    if(cwd!==undefined){
      const at=walk({root,cred},cwd,root);
      if(typeof at==='number')throw new FsError(at);
      if(!at.node)throw new FsError(E.NOENT);
      if(!(at.node instanceof Dir))throw new FsError(E.NOTDIR);
      if(!may(cred,at.node,MAY.EXEC))throw new FsError(E.ACCES);
      pwd={mnt:at.mnt,node:at.node};
    }
    this.signal?.throwIfAborted();
    this.kernel = {vfs, executionEpoch: Object.freeze({})};
    this.cred=cred; this.ns={mnt,uts:new Uts(cred.ns)}; this.tid=number(pids)[0]!; this.pgid=this.sid=this.tid; this.signals=new FileSignals(this,pids);
    this.fds=fds.fork(); this.limits[7]=[BigInt(this.fds.limit),BigInt(Math.max(this.fds.limit,Number(this.limits[7]![1])))];
    this.fs=new Fs(root,pwd);
  }
  readIdentity() {
    const {memory,state} = this;
    return () => { if (state !== 'live' || this.state !== state || this.memory !== memory) throw new ReadLifetimeError(); };
  }
  close() {
    const vm=this.memory?.mappedVm;
    try {
      if (vm) {
        const user=vm.userMemory(this);
        const ptr=(va:bigint)=>{ if(va<0n || va>=BigInt(MAPPED_VM_LIMIT)) throw new FsError(E.FAULT); return Number(va); };
        const load=(va:bigint,n:number)=>new DataView(user.copyIn(ptr(va),n).buffer);
        const store=(va:bigint,v:number)=>{ const b=new Uint8Array(4);new DataView(b.buffer).setUint32(0,v,true);user.copyOut(ptr(va),b); };
        try {
          retireRobustList(this.robustHead,this.tid,{load64:va=>load(va,8).getBigUint64(0,true),load32:va=>load(va,4).getUint32(0,true),
            store32:store, wake() { /* single-task RAM has no other futex waiter */ }});
        } catch (e) { if (!(e instanceof FsError) || e.errno!==E.FAULT) throw e; } // corrupted guest list ends this walk
        if (this.clearTid) try {store(this.clearTid,0);} catch(e){ if (!(e instanceof FsError)||e.errno!==E.FAULT) throw e; }
        vm.flushShared();
      }
    } finally {
      this.state='zombie'; this.signals.close();
      try { vm?.close(); } finally { try {this.fds.letGo();} finally {this.fs.drop();} }
    }
  }
}
// Keep full wait status at the OS boundary. The older file-command entry
// deliberately presents the shell's numeric status for its caller.
const shellStatus=(raw:number)=>raw&127 ? 128+(raw&127) : raw>>>8;
// Inability to retire a CPU leaves its exact backing owned by the failure.
const failedRetirements=new WeakMap<Error,{task:MappedTaskStops;owner:FileProcess}>();
export async function runMappedFiles(cpu: MappedCpu, input: MappedFileInput): Promise<number> {
  return shellStatus(await waitMappedFiles(cpu,input));
}
export async function runStaticMappedFiles(cpu: MappedCpu, input: StaticMappedFileInput): Promise<number> {
  return shellStatus(await waitStaticMappedFiles(cpu,input));
}
export async function waitMappedFiles(cpu: MappedCpu, input: MappedFileInput): Promise<number> {
  const selected = input.sources;
  if (selected.preparedCode !== undefined) throw new TypeError('prepared code cannot enter source-linked execution');
  const {main, interpreter, libraries} = selected;
  if (libraries === undefined) throw new TypeError('an explicit mapped library catalogue is required');
  const sources = {main, interpreter, libraries};
  return runInitial(cpu, input, (owner, path) => planDynamicExec(owner, path, sources));
}
export async function waitStaticMappedFiles(cpu: MappedCpu, input: StaticMappedFileInput): Promise<number> {
  const {source,loadBias}=input;
  return runInitial(cpu, input, (owner, path) => planStaticMappedExec(owner, path, source, loadBias));
}
async function runInitial(cpu: MappedCpu, input: ProcessInput,
    prepare: (owner: FileProcess, path: string) => ReturnType<typeof planDynamicExec> | ReturnType<typeof planStaticMappedExec>): Promise<number> {
  const owner = new FileProcess(input);
  let task:MappedTaskStops|undefined;
  try {
    const {path} = input, argv = [...input.argv], env = [...input.env ?? []];
    if (!argv.length) argv.push('');
    const plan = prepare(owner, path), identity=execIdentity(owner,plan.main.source);
    const dynamic = 'interpreter' in plan ? plan : undefined;
    const interpreter = dynamic?.interpreter;
    const interpreterPermissions=interpreter ? captureExecPermissions(interpreter.source) : () => {};
    const verify = () => { owner.signal?.throwIfAborted(); plan.check(); identity.check(false);
      interpreterPermissions(); owner.signal?.throwIfAborted(); };
    const stack=mappedStack({imageEnd:(interpreter ?? plan.main).end,...plan.aux},argv,env,path,identity.cred);
    if (stack.mapBase >= MAPPED_VM_LIMIT) throw new FsError(E.NOMEM);
    const staged=MappedVm.stage({vfs:owner.kernel.vfs,base:stack.mapBase,pages:stack.mapBase/WASM_PAGE,libraries:dynamic?.libraries,
      entryKind:interpreter ? 'interpreter' : 'static-main',reader:elfObjects},[
      ...loadRegions(plan.main,verify),...(interpreter ? loadRegions(interpreter,verify) : []),
      {kind:'stack',start:stack.stackLow,end:stack.stackTop,prot:3,writes:stack.writes},
    ],verify);
    const entry=BigInt(plan.firstPc), sp=BigInt(stack.sp);
    try {
      if (!staged.pages.permits(plan.aux.phdr,plan.aux.phent*plan.aux.phnum,'read')) throw new FsError(E.NOEXEC);
      owner.fds.exec(); verify();
      const memory=staged.memory, installed=staged.claim(owner,entry,BigInt(plan.aux.entry),stack.sp);
      owner.memory=memory; owner.cred=identity.cred;
      installed(() => { identity.check(true); interpreterPermissions(); });
    } catch (cause) { staged.pages.discard(); throw cause; }
    const vm=owner.memory.mappedVm, signals=owner.signals;
    signals.register();
    // A syscall may grow the Wasm memory and replace its backing buffer.
    // Capture a short-lived kernel copy lease only at the actual signal frame.
    const user=()=>vm.userMemory(owner);
    const stops=task=new MappedTaskStops(cpu,vm.code,{entry,stack:sp,budget:input.budget},()=>vm.checkTaskOwner(owner),owner.signal);
    let state:MappedStop|MappedCodeReady=stops.start(), yieldAfter=performance.now()+8;
    while (state.kind !== 'exit') {
      owner.signal?.throwIfAborted();
      if (signals.killed){stops.retire();return signals.killed;}
      if (state.kind === 'need-code') { state=await stops.supply(state); continue; }
      if (state.kind === 'code-ready') { state=stops.nextCode(state); continue; }
      if (state.kind === 'timeslice') {
        const slice=state;
        // Registered peers and timers need real host turns, including a peer
        // still preparing while this single CPU runs a hot, syscall-free loop.
        if(signals.peers>1||performance.now()>=yieldAfter){
          await new Promise<void>(done=>setTimeout(done,0));yieldAfter=performance.now()+8;
        }
        if(!signals.ready){state=stops.next(slice);continue;}
        const next=await signals.deliver({discard:()=>stops.retire(slice),enter:s=>stops.redirect(slice,s)},
          user,()=>slice.context(),()=>stops.next(slice),owner.signal);
        if(typeof next==='number')return next;state=next;continue;
      }
      const call:MappedSyscall=state, nr=Number(BigInt.asIntN(32,call.number)), a=call.args;
      if (nr===60 || nr===231) { state=stops.exit(call,Number(a[0]&255n)); continue; }
      let result: bigint, fsBase: bigint|undefined, restored:MappedContext|undefined;
      try {
        if(nr===15) {
          try {restored=signals.restore(user(),call.context(0n));}
          catch(cause){if(!(cause instanceof FsError)||cause.errno!==E.FAULT)throw cause;stops.retire(call);return SIG.SEGV;}
          result=0n;
        } else if(nr===62||nr===200||nr===234)result=signals.send(nr,a);
        else if(nr===127){
          if(a[1]>8n)throw new FsError(E.INVAL);
          const b=new Uint8Array(8);new DataView(b.buffer).setBigUint64(0,signals.pending&owner.signalMask,true);
          checkedCopyOut(call,a[0],b.subarray(0,Number(a[1])));result=0n;
        } else if (nr===7) result=await pollFiles(owner,call);
        else if(nr===271)result=await ppollFiles(owner,call);
        else if (nr===9) result=BigInt(vm.mmap(owner,a[0],a[1],a[2],a[3],a[4],a[5]));
        else if (nr===10) result=BigInt(vm.mprotect(owner,a[0],a[1],a[2]));
        else if (nr===11) result=BigInt(vm.munmap(owner,a[0],a[1]));
        else if (nr===12) result=BigInt(vm.brk(owner,a[0]));
        else if (nr===13 || nr===14) {
          const [which,set,old,size]=a, cmd=Number(BigInt.asIntN(32,which));
          if (size!==8n || (nr===13 && (cmd<1 || cmd>64 || (set && (cmd===9 || cmd===19))))) throw new FsError(E.INVAL);
          const bytes=nr===13 ? 32 : 8;
          let input: DataView | null=null;
          if (set) {
            if (call.memory.prefix(set,bytes,'read')!==bytes) throw new FsError(E.FAULT);
            const b=call.memory.copyIn(set,bytes);input=new DataView(b.buffer,b.byteOffset,b.byteLength);
          }
          if (nr===13) {
            const previous=actionOf(owner,cmd), next=input && readAction(input,0);
            if(old) {const bytes=new Uint8Array(32);writeAction(new DataView(bytes.buffer),0,previous);checkedCopyOut(call,old,bytes);}
            if(next) signals.setAction(cmd,next);
          } else {
            const was=owner.signalMask, next=input ? changeMask(was,cmd,input.getBigUint64(0,true)) : was;
            if (old) { const b=new Uint8Array(8);new DataView(b.buffer).setBigUint64(0,was,true);checkedCopyOut(call,old,b); }
            owner.signalMask=next;
          }
          result=0n;
        }
        else if (nr===131) {
          const [set,old]=a, previous=owner.altstack, sp=call.stackPointer;
          const active=previous.size>0n && sp>previous.sp && sp<=previous.sp+previous.size;
          let next:AltStack|undefined;
          if (set) {
            if (active) throw new FsError(E.PERM);
            if (call.memory.prefix(set,24,'read')!==24) throw new FsError(E.FAULT);
            const bytes=call.memory.copyIn(set,24), v=new DataView(bytes.buffer,bytes.byteOffset,24);
            const flags=v.getUint32(8,true), mode=flags&0x7fffffff;
            if (mode>2) throw new FsError(E.INVAL);
            next=mode===2 ? {sp:0n,size:0n,flags:2} :
              {sp:v.getBigUint64(0,true),size:v.getBigUint64(16,true),flags:flags&0x80000000};
            if (mode!==2 && next.size<2048n) throw new FsError(E.NOMEM);
          }
          if (old) {
            const bytes=new Uint8Array(24), v=new DataView(bytes.buffer);
            v.setBigUint64(0,previous.sp,true);v.setUint32(8,previous.flags|(active?1:0),true);
            v.setBigUint64(16,previous.size,true);checkedCopyOut(call,old,bytes);
          }
          if (next) owner.altstack=next;
          result=0n;
        }
        else if (nr===28) result=BigInt(vm.madvise(owner,a[0],a[1],a[2]));
        else if ([2,4,5,6,16,20,21,72,79,89,257,262,267,269].includes(nr)) result=regularPathCall(owner,vm.userMemory(owner),call);
        else if (nr===102 || nr===104 || nr===107 || nr===108) {
          const c=owner.cred;
          result=BigInt(shownIn(c.ns,nr===102?c.uid:nr===104?c.gid:nr===107?c.euid:c.egid,nr===104||nr===108));
        }
        else if(nr===97||nr===160||nr===302){
          if(nr===302&&a[0]!==0n&&a[0]!==BigInt(owner.tid))throw new FsError(E.OPNOTSUPP); // self only
          const r=Number(BigInt.asIntN(32,nr===302?a[1]:a[0]));
          const set=nr===160?a[1]:nr===302?a[2]:0n,get=nr===97?a[1]:nr===302?a[3]:0n,prior=limitAt(owner,r);
          if((nr===97&&!get)||(nr===160&&!set))throw new FsError(E.FAULT);
          if(set){if(call.memory.prefix(set,16,'read')!==16)throw new FsError(E.FAULT);
            const bytes=call.memory.copyIn(set,16),v=new DataView(bytes.buffer,bytes.byteOffset,bytes.length);
            setLimit(owner,r,v.getBigUint64(0,true),v.getBigUint64(8,true));}
          if(get){const b=new Uint8Array(16),v=new DataView(b.buffer);v.setBigUint64(0,prior[0],true);v.setBigUint64(8,prior[1],true);checkedCopyOut(call,get,b);}
          result=0n;
        } else if(nr===118||nr===120){
          const c=owner.cred,group=nr===120,ids=group?[c.gid,c.egid,c.sgid]:[c.uid,c.euid,c.suid];
          for(let i=0;i<3;i++){const b=new Uint8Array(4);new DataView(b.buffer).setUint32(0,shownIn(c.ns,ids[i]!,group),true);checkedCopyOut(call,a[i]!,b);}
          result=0n;
        } else if(nr===115){
          const count=Number(BigInt.asIntN(32,a[0])),c=owner.cred;
          if(count<0||(count&&count<c.groups.length))throw new FsError(E.INVAL);
          if(count){const b=new Uint8Array(4*c.groups.length),v=new DataView(b.buffer);c.groups.forEach((id,i)=>v.setUint32(4*i,shownIn(c.ns,id,true),true));checkedCopyOut(call,a[1],b);}
          result=BigInt(c.groups.length);
        } else if(nr===110)result=0n; // these initial programs have no parent in the guest PID namespace
        else if(nr===111)result=BigInt(owner.pgid);
        else if(nr===121||nr===124)result=signals.identify(a[0],nr===124);
        else if (nr===63) {checkedCopyOut(call,a[0],unameBytes(owner.ns.uts));result=0n;}
        else if (nr===204) {
          // This CPU execution profile has one runnable virtual CPU (0).
          const pid=Number(BigInt.asIntN(32,a[0]));
          if (pid && pid!==owner.tid) throw new FsError(E.SRCH);
          if (a[1]<8n) throw new FsError(E.INVAL);
          const set=new Uint8Array(8);set[0]=1;
          checkedCopyOut(call,a[2],set);result=8n;
        } else if (nr===228 || nr===229) {
          const id=Number(BigInt.asIntN(32,a[0])), ns=owner.clocks.read(id);
          if (ns === undefined) throw new FsError(E.INVAL);
          if (ns === null) throw new FsError(E.OPNOTSUPP); // no task CPU-accounting clock yet
          if (nr===228 || a[1]) {
            const buf=new Uint8Array(16), v=new DataView(buf.buffer), value=nr===229 ? 1n : ns;
            v.setBigInt64(0,value/1000000000n,true);v.setBigInt64(8,value%1000000000n,true);
            checkedCopyOut(call,a[1],buf);
          }
          result=0n;
        }
        else if (nr===273) {
          if (a[1]!==24n) throw new FsError(E.INVAL);
          owner.robustHead=a[0]; result=0n;
        } else if (nr===274) {
          if (a[0]!==0n && a[0]!==BigInt(owner.tid)) throw new FsError(E.SRCH);
          const word=(n:bigint)=>{const b=new Uint8Array(8);new DataView(b.buffer).setBigUint64(0,n,true);return b;};
          checkedCopyOut(call,a[1],word(owner.robustHead));checkedCopyOut(call,a[2],word(24n));result=0n;
        } else if (nr===334) {
          // This single-task kernel does not implement restartable sequences.
          result=-BigInt(E.NOSYS);
        } else if (nr===318) {
          if (a[2]&~7n) throw new FsError(E.INVAL);
          const size=Number(a[1]>65536n?65536n:a[1]), allowed=call.memory.prefix(a[0],size,'write');
          if (size && !allowed) throw new FsError(E.FAULT);
          call.memory.copyOut(a[0],randomBytes(allowed));result=BigInt(allowed);
        }
        else if (nr===158) {
          fsBase=threadFs(a[0],a[1],BigInt(MAPPED_VM_LIMIT),()=>call.fsBase,(ptr,b)=>checkedCopyOut(call,ptr,b));
          result=0n;
        } else result=fileSyscall(owner,call);
      } catch (cause) { owner.signal?.throwIfAborted(); if (!(cause instanceof FsError)) throw cause; result=-BigInt(cause.errno); }
      const normal=():MappedStop=>restored?stops.redirect(call,restored):stops.reply(call,result,fsBase);
      if(!signals.ready){state=normal();continue;}
      const saved=()=>{const s=restored??call.context(result);return fsBase===undefined?s:{...s,fsBase};};
      const next=await signals.deliver({discard:()=>stops.retire(call),enter:s=>stops.redirect(call,s)},
        user,saved,normal,owner.signal);
      if(typeof next==='number')return next;state=next;
    }
    return state.status<<8;
  } finally {
    if(task)try {task.retire();}
    catch(cause){
      const error=new Error('Mapped task retirement was not confirmed; its owners were retained',{cause});
      failedRetirements.set(error,{task,owner});throw error;
    }
    owner.close();
  }
}
