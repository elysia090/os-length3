// TSLinux filesystem services used by distribution and file-command clients.
export {File, Vfs, mountTarget, provide} from './kernel/fs.ts';
export {indexedMount} from './kernel/indexed-dir.ts';
export {captureExecutableSource, type ExecutableSource} from './kernel/executable-source.ts';
export {Description, FdTable} from './kernel/fd.ts';
