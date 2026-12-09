// Source-linked, explicitly static or dynamic. TSLinux owns the stack, original
// ELF bytes, VFS, FD table, TLS-related syscalls and mappings. The guest
// performs its own relocations and initializes its actual PT_TLS block.
import type {MappedCpu, MappedSyscall} from '../sods/userspace.mjs';
import {fileSyscall, type FileOwner} from './file-process.ts';
import {ROOT, shownIn, type Cred} from './kernel/cred.ts';
import type {FdTable} from './kernel/fd.ts';
import {E, FsError, type Vfs} from './kernel/fs.ts';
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
import {threadFs} from './kernel/thread-fs.ts';
import {regularPathCall} from './kernel/regular-path.ts';
import {retireRobustList} from './kernel/robust-list.ts';
import {actionOf,changeMask,installAction,readAction,writeAction} from './kernel/signal-options.ts';
import type {AltStack, SigAction} from './kernel/parts.ts';
import {clocks} from './kernel/clock.ts';
import {randomBytes} from './kernel/flow.ts';

interface ProcessInput {
  readonly vfs: Vfs; readonly mnt: Space; readonly fds: FdTable; readonly cred?: Cred;
  readonly pids?: PidNs; // optional common root namespace for concurrently running file processes
  readonly path: string; readonly argv: readonly string[]; readonly env?: readonly string[];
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
export interface StaticMappedFileInput extends ProcessInput { readonly source: ExecutableSource }
class FileProcess implements FileOwner {
  readonly kernel;
  readonly ns; readonly fs; readonly fds; readonly tid;
  readonly clocks = clocks();
  readonly actions = new Map<number,SigAction>();
  signalMask = 0n;
  altstack:AltStack = {sp:0n,size:0n,flags:2};
  readonly call = null; readonly own = this; readonly noNewPrivs = true;
  clearTid = 0n; robustHead = 0n; cred: Cred;
  state: 'live' | 'zombie' = 'live';
  memory: ReturnType<typeof MappedVm.allocate> | null = null;
  get root() { return this.fs.root; }
  constructor({vfs, mnt, fds, cred = ROOT, pids = new PidNs(null,cred.ns)}: ProcessInput) {
    if (vfs.mount.space !== mnt) throw new TypeError('process mount namespace does not own the executable tree');
    if (pids.parent || pids.owner!==cred.ns || pids.ended) throw new TypeError('unsupported file-process PID namespace');
    this.kernel = {vfs, executionEpoch: Object.freeze({})};
    this.cred=cred; this.ns={mnt,uts:new Uts(cred.ns)}; this.tid=number(pids)[0]!;
    this.fds=fds.fork(); this.fs=new Fs(vfs.who.root);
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
      this.state='zombie';
      try { vm?.close(); } finally { try {this.fds.letGo();} finally {this.fs.drop();} }
    }
  }
}
async function pollFiles(owner:FileProcess,call:MappedSyscall):Promise<bigint> {
  const [ptr,n,timeout]=call.args;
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
  const ms=Number(BigInt.asIntN(32,timeout));
  if (!ready && ms<0) throw new FsError(E.OPNOTSUPP); // no signal/interrupt wait queue in the file profile
  if (!ready && ms) await new Promise<void>(done=>setTimeout(done,ms));
  // Only publish each revents short; poll does not own the caller's fd/events.
  for(let i=0;i<bytes;i+=8) call.memory.copyOut(ptr+BigInt(i+6),entries.subarray(i+6,i+8));
  return BigInt(ready);
}
function checkedCopyOut(call: MappedSyscall, ptr: bigint, b: Uint8Array) {
  if (call.memory.prefix(ptr,b.length,'write') !== b.length) throw new FsError(E.FAULT);
  call.memory.copyOut(ptr,b);
}
export async function runMappedFiles(cpu: MappedCpu, input: MappedFileInput): Promise<number> {
  const selected = input.sources;
  if (selected.preparedCode !== undefined) throw new TypeError('prepared code cannot enter source-linked execution');
  const {main, interpreter, libraries} = selected;
  if (libraries === undefined) throw new TypeError('an explicit mapped library catalogue is required');
  const sources = {main, interpreter, libraries};
  return runInitial(cpu, input, (owner, path) => planDynamicExec(owner, path, sources));
}
export async function runStaticMappedFiles(cpu: MappedCpu, input: StaticMappedFileInput): Promise<number> {
  const source = input.source;
  return runInitial(cpu, input, (owner, path) => planStaticMappedExec(owner, path, source));
}
async function runInitial(cpu: MappedCpu, input: ProcessInput,
    prepare: (owner: FileProcess, path: string) => ReturnType<typeof planDynamicExec> | ReturnType<typeof planStaticMappedExec>): Promise<number> {
  const owner = new FileProcess(input);
  try {
    const {path} = input, argv = [...input.argv], env = [...input.env ?? []];
    if (!argv.length) argv.push('');
    const plan = prepare(owner, path), identity=execIdentity(owner,plan.main.source);
    const dynamic = 'interpreter' in plan ? plan : undefined;
    const interpreter = dynamic?.interpreter;
    const interpreterPermissions=interpreter ? captureExecPermissions(interpreter.source) : () => {};
    const verify = () => { plan.check(); identity.check(false); interpreterPermissions(); };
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
    const vm=owner.memory.mappedVm;
    let state=cpu(vm.code,{entry,stack:sp});
    while (state.kind !== 'exit') {
      if (state.kind === 'need-code') { state=await state.resume(); continue; }
      if (state.kind === 'timeslice') { state=state.resume(); continue; }
      const call=state, nr=Number(BigInt.asIntN(32,call.number)), a=call.args;
      if (nr===60 || nr===231) { state=call.exit(Number(a[0]&255n)); continue; }
      let result: bigint, fsBase: bigint|undefined;
      try {
        if (nr===7) result=await pollFiles(owner,call);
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
            if(next) installAction(owner.actions,cmd,next);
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
      } catch (cause) { if (!(cause instanceof FsError)) throw cause; result=-BigInt(cause.errno); }
      state=call.resume(result,{fsBase});
    }
    return state.status;
  } finally { owner.close(); }
}
