// TSLinux filesystem services used by distribution and file-command clients.
import {openUserspace} from '../sods/userspace.mjs';

export {File, Vfs, mountTarget, provide} from './kernel/fs.ts';
export {indexedMount} from './kernel/indexed-dir.ts';
export {captureExecutableSource, type ExecutableSource} from './kernel/executable-source.ts';
export {Description, FdTable} from './kernel/fd.ts';

/** Prepare one executable from this VFS. Each run gets new CPU state and fd
 * slots while inheriting actual open descriptions and their offsets. */
export async function openFileCommands(compiler: Uint8Array | WebAssembly.Module) {
  // Start the resident open before yielding: callers may immediately reuse its bytes.
  const [translate, {fileCommands}] = await Promise.all([openUserspace(compiler), import('./file-commands.ts')]);
  return fileCommands(translate);
}
