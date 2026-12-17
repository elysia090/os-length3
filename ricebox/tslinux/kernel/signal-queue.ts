// Shared by each real TSLinux execution backend. Linux signal dispositions,
// coalescing and selection do not depend on the CPU register layout.
import {CAP,capable,type Cred} from './cred.ts';
import type {SigInfo} from './parts.ts';

export const SIG = {HUP: 1, INT: 2, QUIT: 3, ILL: 4, TRAP: 5, ABRT: 6, BUS: 7, FPE: 8, KILL: 9, USR1: 10, SEGV: 11,
  USR2: 12, PIPE: 13, ALRM: 14, TERM: 15, STKFLT: 16, CHLD: 17, CONT: 18, STOP: 19, TSTP: 20, TTIN: 21, TTOU: 22,
  URG: 23, XCPU: 24, XFSZ: 25, VTALRM: 26, PROF: 27, WINCH: 28, IO: 29, PWR: 30, SYS: 31};
export const NSIG = 64;
export const SA = {NOCLDSTOP: 1, NOCLDWAIT: 2, SIGINFO: 4, RESTORER: 0x04000000, ONSTACK: 0x08000000,
  RESTART: 0x10000000, NODEFER: 0x40000000, RESETHAND: 0x80000000};
export const SI = {USER: 0, KERNEL: 0x80, QUEUE: -1, TKILL: -6};
export const CLD = {EXITED: 1, KILLED: 2, DUMPED: 3, TRAPPED: 4, STOPPED: 5, CONTINUED: 6};
export const bit = (sig: number): bigint => 1n << BigInt(sig - 1);
/** What a signal does when nothing else is asked: 'term', 'core', 'ign', 'stop' or 'cont'. */
export function defaultAction(sig: number): 'term' | 'core' | 'ign' | 'stop' | 'cont' {
  switch (sig) {
    case SIG.CHLD: case SIG.URG: case SIG.WINCH: return 'ign';
    case SIG.CONT: return 'cont';
    case SIG.STOP: case SIG.TSTP: case SIG.TTIN: case SIG.TTOU: return 'stop';
    case SIG.QUIT: case SIG.ILL: case SIG.TRAP: case SIG.ABRT: case SIG.BUS: case SIG.FPE: case SIG.SEGV:
    case SIG.XCPU: case SIG.XFSZ: case SIG.SYS: return 'core';
    default: return 'term';
  }
}

// Linux's ignored disposition is not every default action. SIGCONT has a
// continue side effect at send time even when its disposition ignores delivery.
export function ignoredDisposition(sig:number,handler:bigint):boolean {
  return handler===1n || (!handler && (defaultAction(sig)==='ign' || sig===SIG.CONT));
}

/** Signals waiting to be taken: a mask, and what each one says (standard ones once, real-time ones queued). */
export class Pending {
  mask = 0n;
  readonly info = new Map<number, SigInfo[]>();
  add(sig: number, info: SigInfo): boolean {
    const b = bit(sig);
    if (sig < 32 && this.mask & b) return false; // a standard signal already pending is not pending twice
    this.mask |= b;
    const q = this.info.get(sig);
    if (q) q.push(info); else this.info.set(sig, [info]);
    return true;
  }
  take(sig: number): SigInfo {
    const q = this.info.get(sig);
    const info = q?.shift() ?? {signo: sig, code: SI.KERNEL};
    if (!q?.length) { this.info.delete(sig); this.mask &= ~bit(sig); }
    return info;
  }
  drop(mask: bigint): void {
    for (let sig = 1; sig <= NSIG; sig++) if (mask & this.mask & bit(sig)) { this.info.delete(sig); this.mask &= ~bit(sig); }
  }
}

const synchronous = bit(SIG.SEGV) | bit(SIG.BUS) | bit(SIG.ILL) | bit(SIG.TRAP) | bit(SIG.FPE) | bit(SIG.SYS);
/** The same selection for a wait and for delivery: the thread queue first,
 * then the process queue, synchronous first, lowest signal number first. */
export function peekPending(thread:Pending,process:Pending,mask:bigint): {sig:number;from:Pending} | null {
  if(!((thread.mask|process.mask)&~mask))return null;
  for (const from of [thread,process]) {
    const m = from.mask & ~mask;
    if (!m) continue;
    const pick = m & synchronous ? m & synchronous : m;
    for (let sig = 1; sig <= NSIG; sig++) if (pick & bit(sig)) return {sig,from};
  }
  return null;
}
export function nextPending(thread:Pending,process:Pending,mask:bigint): {sig:number;info:SigInfo} | null {
  const next=peekPending(thread,process,mask);
  return next&&{sig:next.sig,info:next.from.take(next.sig)};
}

/** The sender's real/effective ID, the target's real/saved ID, the target
 * user namespace, and SIGCONT within one session determine permission. */
export function maySignalProcess(from:{cred:Cred;sid:number},to:{cred:Cred;sid:number},sig:number):boolean {
  const c=from.cred,t=to.cred;
  return c.euid===t.suid||c.euid===t.uid||c.uid===t.suid||c.uid===t.uid||
    capable(c,CAP.KILL,t.ns)||(sig===SIG.CONT&&from.sid===to.sid);
}
