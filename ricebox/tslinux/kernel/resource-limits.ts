import {STACK_BYTES} from './exec/stack.ts';
import {E,FsError} from './fs.ts';
import type {FdTable} from './fd.ts';

/**
 * Resource limits a first process has ([soft, hard], RLIMIT_CPU on), as Linux gives them (systemd's descriptors: 1024,
 * raised to 524288 by whoever asks): unlimited is all ones.
 */
const INF = 0xffffffffffffffffn;
const RLIMITS: [bigint, bigint][] = [[INF, INF], [INF, INF], [INF, INF], [BigInt(STACK_BYTES), INF], [0n, INF], [INF, INF], [63432n, 63432n],
  [1024n, 524288n], [8n << 20n, 8n << 20n], [INF, INF], [INF, INF], [63432n, 63432n], [819200n, 819200n], [0n, 0n], [0n, 0n], [INF, INF]];
export function resourceLimits(parent:readonly (readonly [bigint,bigint])[]=RLIMITS):[bigint,bigint][] {
  return parent.map(([soft,hard])=>[soft,hard]);
}
export function limitAt(target:{limits:[bigint,bigint][]},resource:number):[bigint,bigint] {
  const limit=target.limits[resource];if(!limit)throw new FsError(E.INVAL);return limit;
}
export function setLimit(target:{limits:[bigint,bigint][];fds:FdTable},resource:number,soft:bigint,hard:bigint) {
  const was=limitAt(target,resource);
  if(soft>hard)throw new FsError(E.INVAL);
  if(hard>was[1])throw new FsError(E.PERM);
  target.limits[resource]=[soft,hard];
  if(resource===7)target.fds.limit=Number(soft);
}
