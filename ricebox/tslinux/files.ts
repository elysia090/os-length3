// Explicit static ELF + inherited regular descriptions. This does not select or
// replace linux(), RemoteKernel, an executable's interpreter, or a machine.
import {openUserspace, type ProcessInput} from '../sods/userspace.mjs';
import {runFileProcess} from './file-process.ts';
import {Cred, HOST, NOBODY} from './kernel/cred.ts';
import {FdTable} from './kernel/fd.ts';
import {E, FsError, Vfs} from './kernel/fs.ts';
import {execSource, ExecPreparationChangedError} from './kernel/exec/file-source.ts';

export {File, Vfs, mountTarget} from './kernel/fs.ts';
export {Description, FdTable} from './kernel/fd.ts';

// Match the userspace image's fixed unprivileged identity; never inherit a host
// identity or silently acquire file capabilities/set-ID on exec.
const nobody = Object.freeze(new Cred({ns: HOST, uid: NOBODY, euid: NOBODY, suid: NOBODY, fsuid: NOBODY,
  gid: NOBODY, egid: NOBODY, sgid: NOBODY, fsgid: NOBODY, groups: [], permitted: 0n, effective: 0n, bounding: 0n}));

/** Prepare one executable from this VFS. Each run gets new CPU state and fd
 * slots while inheriting actual open descriptions and their offsets. */
export async function openFileCommands(compiler: Uint8Array | WebAssembly.Module) {
  const translate = await openUserspace(compiler);
  type Command = (fds: FdTable, options?: ProcessInput) => Promise<number>;
  function prepare(vfs: Vfs, path: string): Command;
  function prepare(vfs: Vfs, path: string, acquire: () => Promise<void>): Promise<Command>;
  function prepare(vfs: Vfs, path: string, acquire?: () => Promise<void>): Command | Promise<Command> {
    if (!(vfs instanceof Vfs) || typeof path !== 'string' || !path.startsWith('/') || path.includes('\0'))
      throw new TypeError('expected an absolute path in the supplied VFS');
    const root = {mnt: vfs.mount, node: vfs.root}, caller = {root, fs: {root, pwd: root}, cred: nobody};
    const fence = () => {
      if (vfs.mount !== root.mnt || vfs.root !== root.node) throw new ExecPreparationChangedError();
    };
    const selected = () => {
      const s = execSource(caller, path, fence, true);
      if (s.at.node.mode & 0o6000) throw new FsError(E.ACCES); // not a credential-transition API
      return s;
    };
    const source = selected(), {node, mnt} = source.at;
    const current = () => {
      source.check();
      const fresh = selected().at;
      if (fresh.node !== node || fresh.mnt !== mnt) throw new ExecPreparationChangedError();
    };
    function finish(): Command {
      current();
      // The synchronous translator owns its snapshot. No unverified data or
      // stale authority can survive an optional asynchronous acquisition.
      const size = node.size, data = node.data;
      if (node.size !== size || data.byteLength < size) throw new FsError(E.IO);
      current();
      const image = translate(data.subarray(0, size));
      current();
      return (fds, options = {}) => {
        if (!(fds instanceof FdTable)) throw new TypeError('expected a TSLinux descriptor table');
        current();
        return runFileProcess(image, fds, {...options, argv: options.argv ?? [path]});
      };
    }
    // The mount may stage this particular file asynchronously, but only after
    // the real pathname and inode grant. Recheck it before translating.
    return acquire ? acquire().then(finish) : finish();
  }
  return prepare;
}
