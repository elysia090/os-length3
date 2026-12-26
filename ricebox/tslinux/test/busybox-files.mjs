// Shared witness: direct Node and the real browser module Worker call the
// same production translator, VFS, descriptor table, and single-task runner.
import {runFileProcess} from '../file-process.ts';
import {Description, FdTable} from '../kernel/fd.ts';
import {Vfs} from '../kernel/fs.ts';

export async function exercise({openUserspace, startUserspace}, compiler, elf, input) {
  const vfs = new Vfs(), fds = new FdTable();
  try {
    const image = (await openUserspace(compiler))(vfs.writeFile('/busybox', elf, 0o555).bytes());
    for (const [fd, path] of ['/stdin', '/stdout', '/stderr'].entries()) {
      const node = vfs.writeFile(path, fd === 0 ? input : new Uint8Array(0));
      fds.install(new Description('file', {node, flags: fd === 0 ? 0 : 1}), {fd});
    }
    const status = [];
    for (const applet of ['true', 'cat'])
      status.push(await runFileProcess(() => startUserspace(image, {argv: ['busybox', applet], env: []}), fds));
    return {status, stdout: [...vfs.readFile('/stdout')], stderr: [...vfs.readFile('/stderr')],
      offsets: [0, 1, 2].map(fd => fds.get(fd).offset), code: image.work};
  } finally { fds.letGo(); }
}
