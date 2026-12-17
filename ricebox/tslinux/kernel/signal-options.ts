// x86-64 kernel signal table and sigset representation. The process owns
// the actions, the task owns its mask; copying bytes is the caller's job.
import type {SigAction} from './parts.ts';
import {E, FsError} from './fs.ts';

export const unblockable = (1n << 8n) | (1n << 18n); // SIGKILL, SIGSTOP
export const actionOf = (proc: {readonly actions: Map<number,SigAction>}, sig: number): SigAction =>
  proc.actions.get(sig) ?? {handler:0n, flags:0, restorer:0n, mask:0n};
export function readAction(v: DataView, at: number): SigAction {
  return {handler:v.getBigUint64(at,true),flags:v.getUint32(at+8,true),restorer:v.getBigUint64(at+16,true),
    mask:v.getBigUint64(at+24,true)&~unblockable};
}
export function writeAction(v: DataView, at: number, a: SigAction): void {
  v.setBigUint64(at,a.handler,true);v.setBigUint64(at+8,BigInt(a.flags>>>0),true);
  v.setBigUint64(at+16,a.restorer,true);v.setBigUint64(at+24,a.mask,true);
}
export function installAction(table: Map<number,SigAction>, sig: number, next: SigAction): void {
  if (!next.handler && !next.flags) table.delete(sig); else table.set(sig,next);
}
export function changeMask(was:bigint,how:number,set:bigint):bigint {
  if (how===0) return (was|set)&~unblockable;
  if (how===1) return (was&~set)&~unblockable;
  if (how===2) return set&~unblockable;
  throw new FsError(E.INVAL);
}
