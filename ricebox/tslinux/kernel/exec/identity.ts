// Identity and executable permissions shared by the static and mapped exec paths.
import {asProgram, idIn, type Cred} from '../cred.ts';
import {MNT} from '../fs.ts';
import {ExecPreparationChangedError, type ExecSource, type ExecSourceOwner} from './source.ts';

export interface ExecIdentity { readonly cred: Cred; readonly dumpable: boolean; check(installed: boolean): void }

/** File policy can outlive the caller's original memory and credentials. */
export function captureExecPermissions({at: {mnt, node}}: ExecSource): () => void {
  const {mode, uid, gid} = node, mask = MNT.NOEXEC | MNT.NOSUID, flags = mnt.flags & mask;
  return () => {
    if (node.mode !== mode || node.uid !== uid || node.gid !== gid || (mnt.flags & mask) !== flags)
      throw new ExecPreparationChangedError();
  };
}

export function execIdentity(p: ExecSourceOwner, source: ExecSource): ExecIdentity {
  const {mnt, node} = source.at, c = p.cred;
  const suid = !(mnt.flags & MNT.NOSUID) && !p.noNewPrivs;
  const setuid = suid && node.mode & 0o4000 && idIn(c.ns, node.uid) >= 0 ? node.uid : -1;
  const setgid = suid && (node.mode & 0o2010) === 0o2010 && idIn(c.ns, node.gid, true) >= 0 ? node.gid : -1;
  const next = asProgram(c, setuid, setgid);
  const cred = p.noNewPrivs ? next.with({permitted: next.permitted & (c.permitted | next.ambient),
    effective: next.effective & (c.permitted | next.ambient)}) : next;
  const file = captureExecPermissions(source), {fs, noNewPrivs} = p;
  const {root, pwd} = fs, epoch = p.kernel.executionEpoch;
  return {cred, dumpable: setuid < 0 && setgid < 0, check(installed) {
    // Old mapping/descriptor retirement may call back into the host. Do not
    // install previously computed credentials if their grant was revoked.
    file();
    if (p.noNewPrivs !== noNewPrivs || p.cred !== (installed ? cred : c) || p.fs !== fs ||
        fs.root !== root || fs.pwd !== pwd || p.kernel.executionEpoch !== epoch)
      throw new ExecPreparationChangedError();
  }};
}
