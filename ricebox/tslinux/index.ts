// Ricebox's explicitly selected kernel-less Linux mode. Programs translated by
// Sods see this kernel's process, file, signal, socket and console services.
// This mode does not boot (or stand in for a failed boot of) a guest kernel.
import {canRunApart, said as told} from '../host/platform.ts';
import {Kernel, type Image, type SourceBoundExecutable} from './kernel/process.ts';
import {RemoteKernel, type Apart} from './kernel/remote.ts';
import {Vfs} from './kernel/fs.ts';
import type {Segment} from '../sods/runtime/translation/share.ts';
export {loadTranslator} from '../sods/runtime/translation/translator.ts';
export {Vfs, mountTarget, provide, type File} from './kernel/fs.ts';
export {indexedMount} from './kernel/indexed-dir.ts';
export {captureExecutableSource, type ExecutableSource} from './kernel/executable-source.ts';
export {Mirror} from './kernel/mirror.ts';
export {ExecCommitError, Kernel, prepareMappedInitial, validConsoleWindow, type HeldMappedTask, type Image, type Pumped, type SourceBoundExecutable} from './kernel/process.ts';
export {captureMappedLibraries, type MappedLibraries} from './kernel/mapped-libraries.ts';
export {capturePreparedMappedCode, type PreparedMappedCode, type PreparedMappedInput} from './kernel/exec/prepared-mapped-code.ts';
export type {DynamicSources} from './kernel/exec/dynamic-plan.ts';
export {RemoteKernel, warmThreads} from './kernel/remote.ts';
export {keeper, type Kept, type Reading, type RetirableReading} from './kernel/keeper.ts';
export {readOnce as readImages} from '../host/read-once.ts';
export {said, type Said} from './kernel/waiting.ts';
export type {Console, Far, Outside} from './kernel/parts.ts';

/** A program of the tree given with its translation: its module, its data beside it, and whether it was made for memory shared between threads. */
export interface Translated { path: string; module?: WebAssembly.Module | null; segments?: Segment[] | null; shared?: boolean }
/** What a Linux is started with: a kernel's own (its tree, its translator, its console, what is kept), and these. */
export interface Options extends Apart {
  /** Programs given with their translations: each runs its own from its first run. */
  translated?: Translated[];
  /** Threads take turns on this thread even where they could run apart (SODS_INLINE=1 says the same from outside). */
  inline?: boolean;
}

/**
 * A Linux on this host. Its threads each run in a Worker of their own, all at once, where the host shares memory
 * between threads and lets one wait on it (host.ts canRunApart) and every translation given was made for shared
 * memory; otherwise they take turns on this thread. Which it is, is the kernel's class (RemoteKernel, or Kernel).
 */
export function linux({translated = [], inline = false, ...made}: Options): Kernel {
  const apart = !inline && !told('SODS_INLINE') && canRunApart() && translated.every((p) => !p.module || p.shared);
  const k = apart ? new RemoteKernel(made) : new Kernel(made);
  for (const p of translated) if (p.module) k.prebuilt(k.vfs.file(p.path), p.module, p.segments ?? null);
  return k;
}

export interface PreparedLinuxOptions extends Omit<Options, 'translated' | 'vfs'> {
  vfs: Vfs;
  executables: readonly SourceBoundExecutable[];
  /** Move exact private segment buffers only after the whole batch passes
   * preflight. A later kernel construction or attachment error does not
   * give the buffers back. Without this option the inputs stay borrowed. */
  takeSegmentBuffers?: boolean;
}
export interface PreparedLinux { kernel: Kernel; attached: ReadonlyMap<string, Image> }

/**
 * An attachment failed after kernel construction. This owner remains available
 * for explicit retirement; neither rollback nor a physical Worker stop is
 * implied. Constructor failures remain ordinary linux() constructor failures.
 */
export class PreparedLinuxError extends Error {
  readonly kernel: Kernel;
  readonly attached: ReadonlyMap<string, Image>;
  constructor(cause: unknown, kernel: Kernel, attached: ReadonlyMap<string, Image>) {
    super('Prepared Linux attachment failed; kernel ownership retained', {cause});
    this.name = 'PreparedLinuxError'; this.kernel = kernel; this.attached = attached;
  }
}

/**
 * Additive prepared-tree profile. No source payload is demanded. The release
 * owner authenticates source/artifact identity; this API protects the captured
 * inode/revision association, not the correctness of a claimed translation.
 * Invalid admissions are rejected before constructing a kernel. Changed sources
 * are simply absent from attached; ordinary TSLinux exec handles those files.
 *
 * All artifacts must have one compiled memory mode. linux() still owns backend
 * choice. Shared artifacts also work inline, with a shared guest Memory, when
 * Workers are disabled/unavailable. Compiled-module import limits are not
 * introspectable here: shared is trusted preparation metadata, not a rewrite.
 */
export function preparedLinux({vfs, executables, inline = false, takeSegmentBuffers = false, ...made}: PreparedLinuxOptions): PreparedLinux {
  if (!(vfs instanceof Vfs) || !Array.isArray(executables) || typeof takeSegmentBuffers !== 'boolean' || 'translated' in made) {
    throw new TypeError('Invalid prepared Linux input');
  }
  const checked = Kernel.stageSourceImages(vfs, executables, takeSegmentBuffers);
  const kernel = linux({...made, vfs, inline: inline || checked.shared === false});
  if (checked.shared === true) kernel.shared = true;
  const attached = new Map<string, Image>();
  try { checked.install(kernel, attached); }
  catch (cause) { throw new PreparedLinuxError(cause, kernel, attached); }
  return {kernel, attached};
}
