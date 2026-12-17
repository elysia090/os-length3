// Static file execution in the caller's TSLinux namespace.
import {openUserspace, startUserspace, type ProcessInput, type UserTranslator} from '../sods/src/sdk/userspace.ts';
import {runFileProcess} from './file-process.ts';
import {Cred, HOST, NOBODY} from './kernel/cred.ts';
import {FdTable} from './kernel/fd.ts';
import {E, FsError, Vfs} from './kernel/fs.ts';
import {execSource, ExecPreparationChangedError} from './kernel/exec/file-source.ts';

// Match the userspace image's fixed unprivileged identity; never inherit a host
// identity or silently acquire file capabilities/set-ID on exec.
const nobody = Object.freeze(new Cred({ns: HOST, uid: NOBODY, euid: NOBODY, suid: NOBODY, fsuid: NOBODY,
  gid: NOBODY, egid: NOBODY, sgid: NOBODY, fsgid: NOBODY, groups: [], permitted: 0n, effective: 0n, bounding: 0n}));

/** Prepare an original static executable. Take the compiler's resident
 * snapshot before yielding; the caller can immediately reuse its bytes. */
export async function openFileCommands(compiler: Uint8Array | WebAssembly.Module) {
  return fileCommands(await openUserspace(compiler));
}

export function fileCommands(translate: UserTranslator) {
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
        const input = {...options, argv: options.argv ?? [path]};
        return runFileProcess(() => startUserspace(image, input), fds);
      };
    }
    // The mount may stage this particular file asynchronously, but only after
    // the real pathname and inode grant. Recheck it before translating.
    return acquire ? acquire().then(finish) : finish();
  }
  return prepare;
}
