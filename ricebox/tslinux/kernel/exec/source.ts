// The scheduled path adds the live process fence to the same file authority
// used by ordinary prepared commands. Keep errors and checks single-identity.
import type {Proc} from '../parts.ts';
import {ExecPreparationChangedError} from './file-source.ts';
export {execSource, sourceRevision, ExecPreparationChangedError, ImageSourceChangedError, type ExecSource} from './file-source.ts';

/** The calling context required for pathname permission and source checks. */
export interface ExecSourceOwner extends Pick<Proc, 'readIdentity' | 'fs' | 'root' | 'cred' | 'noNewPrivs' | 'call'> {
  readonly ns: Pick<Proc['ns'], 'mnt'>;
  readonly own: object | undefined;
  readonly kernel: {readonly executionEpoch: object};
}

/** An unpublished initial process has no task until its exec is planned. */
export function execScope(process: ExecSourceOwner): () => void {
  const identity = process.readIdentity(), task = process.own;
  const kernel = process.kernel, executionEpoch = kernel.executionEpoch;
  const {fs, ns, cred, noNewPrivs, call} = process, {root, pwd} = fs;
  const rootMount = root.mnt, rootNode = root.node, cwdMount = pwd.mnt, cwdNode = pwd.node, mountSpace = ns.mnt;
  return () => {
    identity();
    if (kernel.executionEpoch !== executionEpoch || (task && task !== process.own) || process.fs !== fs || fs.root !== root || fs.pwd !== pwd ||
        root.mnt !== rootMount || root.node !== rootNode || pwd.mnt !== cwdMount || pwd.node !== cwdNode ||
        process.call !== call || process.ns !== ns || ns.mnt !== mountSpace || process.cred !== cred || process.noNewPrivs !== noNewPrivs)
      throw new ExecPreparationChangedError();
  };
}
