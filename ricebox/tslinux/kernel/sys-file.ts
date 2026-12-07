import {ReadLifetimeError} from './read-lifetime.ts';
// File, directory, descriptor and pipe system calls. Handlers run with
// `this` bound to the calling Process (`this.task` the thread, `this.call`
// the call, whose `state` lasts while it waits) and throw FsError for errno
// results, or Wait for a call to be made again once something changed. Where
// a failure is what is most often asked (a name looked up that is not there),
// its errno is given back negated instead, as the call's value: a throw cost
// more than the call.

import {Description, PIPE_BUF, Pipe, flock, unflock, type Interest} from './fd.ts';
import * as net from './sys-net.ts';
import {Listing, Made, madeOf} from './made.ts';
import {MAPPED_COPY_LIMIT} from './mapped-vm.ts';
import {Dir, Device, E, ending, Fifo, File, FILE_MOST, FsError, Link, Memfd, MNT, S_IFBLK, S_IFCHR, S_IFDIR, S_IFIFO, S_IFLNK, S_IFMT, S_IFREG, S_IFSOCK, SocketName, WALK, device, pathOf, walk, type Entry, type Found, type Mount, type Place} from './fs.ts';
import {CAP, MAY, capable, capableOver, idOf, may, owns, shownIn} from './cred.ts';
import {take} from './mount.ts';
import * as pty from './pty.ts';
import {TimerFd, capTimerTime} from './timerfd.ts';
import {clocks, readTimespec} from './clock.ts';
import {byNr, nrIn} from './space.ts';
import {Wait, utf8} from './flow.ts';
import type {Calls, Kern, Proc, Termios} from './parts.ts';
import {SIG, SI, UNBLOCKABLE, actionOf, bit, deliverable, send, signalRead, signalReady} from './signal.ts';
import {epoch, steady} from '../../sods/runtime/host.ts';

const AT_FDCWD = -100;
const O = {WRONLY: 1, RDWR: 2, CREAT: 0x40, EXCL: 0x80, TRUNC: 0x200, APPEND: 0x400, NONBLOCK: 0x800,
  DIRECTORY: 0x10000, NOFOLLOW: 0x20000, CLOEXEC: 0x80000};
const AT = {SYMLINK_NOFOLLOW: 0x100, REMOVEDIR: 0x200, NO_AUTOMOUNT: 0x800, EMPTY_PATH: 0x1000};

declare module './fs.ts' {
  interface Fifo {
    /** Opens that wait for the other end, by the process whose open it is. */
    pending?: Map<Proc, Description>;
  }
}

/** What a stat says of: a node, or what a descriptor without one stands for (a pipe, the console, a socket). */
interface Statted {
  mode: number; ino: number; nlink: number; uid: number; gid: number; mtime: number; rdev?: number; size?: number;
  /** The device it is on: the root's file system (1) unless said (a pipe's is pipefs). */
  dev?: number;
  atime?: number; atimeNs?: number; mtimeNs?: number; ctime?: number;
  readonly isFile: boolean; readonly isDir: boolean; readonly isLink: boolean;
}
/** A time a call sets: now, left as it is, or [seconds, nanoseconds]. */
type Time = 'now' | 'omit' | [number, number];

const N = (x: bigint): number => Number(BigInt.asIntN(64, x));
/** pipefs's device, as Linux numbers it (0:12). */
const PIPEFS = 12;
const fail = (errno: number): never => { throw new FsError(errno); };
const enc = new TextEncoder();

/** What `d` has open, as its kind has it (a file, a directory, a device, a pipe, an eventfd's counter, an epoll's list). */
const fileOf = (d: Description): File => (d.node instanceof File ? d.node : fail(E.BADF));
const dirOf = (d: Description): Dir => (d.node instanceof Dir ? d.node : fail(E.NOTDIR));
const deviceOf = (d: Description): Device => (d.node instanceof Device ? d.node : fail(E.BADF));
const pipeOf = (d: Description): Pipe => d.pipe ?? fail(E.BADF);
const counterOf = (d: Description) => d.event ?? fail(E.BADF);
const interestOf = (d: Description) => d.interest ?? fail(E.INVAL);

function readEvent(d: Description, length: number, copy: (bytes: Uint8Array) => void): number {
  if (length < 8) fail(E.INVAL);
  const counter = counterOf(d);
  if (!counter.count) { if (d.flags & O.NONBLOCK) fail(E.AGAIN); throw new Wait(); }
  const n = counter.semaphore ? 1n : counter.count;
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, n, true);
  copy(bytes);
  counter.count -= n;
  counter.changes++;
  return 8;
}

function writeEvent(d: Description, n: bigint): number {
  if (n === 0xffffffffffffffffn) fail(E.INVAL);
  const counter = counterOf(d);
  if (counter.count + n > 0xfffffffffffffffen) { if (d.flags & O.NONBLOCK) fail(E.AGAIN); throw new Wait(); }
  counter.count += n;
  counter.changes++;
  return 8;
}

/** Where a path that is not from the root starts: where the process works, or what `dirfd` holds open. */
function base(p: Proc, dirfd: bigint): Place {
  // (An int, as Linux takes it: its low 32 bits. AT_FDCWD written into a 32-bit register comes with nothing above it.)
  const fd = Number(BigInt.asIntN(32, dirfd));
  if (fd === AT_FDCWD) return p.fs.pwd;
  const d = p.fds.get(fd) ?? fail(E.BADF);
  return d.mnt && d.node ? {mnt: d.mnt, node: d.node} : fail(E.NOTDIR);
}

/** `name` walked from `dirfd` by `p` (fs.ts walk): where it came to, or the errno. One from the root asks nothing of `dirfd`. */
const look = (p: Proc, dirfd: bigint, name: string, how = WALK.FOLLOW): Found | number =>
  walk(p, name, name.charCodeAt(0) === 47 && !(how & (WALK.BENEATH | WALK.IN_ROOT)) ? p.fs.root : base(p, dirfd), how);

/** What is at `name`, and the mount it is in. Thrown: the walk's errno, or ENOENT where nothing is there. */
function at(p: Proc, dirfd: bigint, name: string, follow = true): Found & {node: Entry} {
  const r = look(p, dirfd, name, follow ? WALK.FOLLOW : 0);
  if (typeof r === 'number') return fail(r);
  return r.node ? r as Found & {node: Entry} : fail(E.NOENT);
}

/** What a call names: by its path from `dirfd`, or (no path, or an empty one, where `empty` allows it) what `dirfd` itself is. */
function named(p: Proc, dirfd: bigint, address: bigint, follow: boolean, empty: boolean): {mnt: Mount | null; node: Entry} {
  if (empty && (!N(address) || !p.bytes[N(address)])) return byDescriptor(p, dirfd);
  return at(p, dirfd, path(p, address), follow);
}

function byDescriptor(p: Proc, dirfd: bigint): {mnt: Mount | null; node: Entry} {
  if (Number(BigInt.asIntN(32, dirfd)) === AT_FDCWD) return p.fs.pwd;
  const d = descriptor(p, dirfd);
  return {mnt: d.mnt, node: d.node ?? fail(E.BADF)};
}

/** A change to what `mnt` shows is refused where it, or its file system, is read-only (EROFS). */
const writable = (mnt: Mount | null): void => { if (mnt && (mnt.flags & MNT.RDONLY || mnt.sb.readonly)) fail(E.ROFS); };

/**
 * The directory a new name goes in, where the walk `r` found none there: one that still lies somewhere (in one
 * removed nothing is made: ENOENT), in a mount that is written to, that is not made as it is looked at, and that
 * the caller may write to and search.
 */
function making(p: Proc, r: Found): Dir {
  if (r.node || r.held !== undefined) fail(E.EXIST);
  const dir = r.parent;
  if (dir.lies === false) fail(E.NOENT);
  writable(r.up);
  if (dir instanceof Listing) fail(dir.refuses);
  if (!may(p.cred, dir, MAY.WRITE | MAY.EXEC)) fail(E.ACCES);
  return dir;
}
/** `node`, new in `dir`: its owner the one who makes it; its group the directory's where that is set-group-ID (and a directory made there is too). */
function owned<T extends Entry>(p: Proc, dir: Dir, node: T): T {
  const c = p.cred;
  node.uid = c.fsuid;
  node.gid = dir.mode & 0o2000 ? dir.gid : c.fsgid;
  if (dir.mode & 0o2000 && node.isDir) node.mode |= 0o2000;
  return node;
}
/**
 * A name about to be taken out of its directory (unlink, rmdir, a rename's two): the mount written to, the directory
 * one the caller may write to and search, and, in a sticky directory, the file or the directory the caller's own.
 */
function taking(p: Proc, r: Found & {node: Entry}): void {
  const dir = r.parent, c = p.cred;
  writable(r.up);
  if (dir instanceof Listing && !dir.rmdir) fail(dir.refuses);
  if (!may(c, dir, MAY.WRITE | MAY.EXEC)) fail(E.ACCES);
  if (dir.mode & 0o1000 && c.fsuid !== r.node.uid && c.fsuid !== dir.uid && !capableOver(c, r.node, CAP.FOWNER)) fail(E.PERM);
}
/** What is mounted on `node` in other namespaces goes with it (in the caller's own, it would have been in the way). */
const uncover = (node: Entry): void => { for (const m of [...node.covered ?? []]) take(m, true); };

function path(p: Proc, address: bigint): string {
  return p.cstring(N(address)) || fail(E.NOENT);
}

/** `n` (a safe integer, negative too) at `at` as a 64-bit little-endian word, in two halves: no BigInt made for it. */
function put64(v: DataView, at: number, n: number): void {
  v.setUint32(at, n >>> 0, true);
  v.setInt32(at + 4, Math.floor(n / 4294967296), true);
}

/** A struct stat as it is made: put together here, then put in the guest's memory at once (in it whole, or EFAULT). */
const STAT = new Uint8Array(144), STAT_WORDS = new DataView(STAT.buffer);

function writeStat(p: Proc, address: bigint, node: Statted, mnt: Mount | null = null): number {
  const v = STAT_WORDS, at = 0, ns = p.cred.ns;
  STAT.fill(0);
  const size = node.isFile || node.isLink ? node.size ?? 0 : node.isDir ? 4096 : 0;
  put64(v, at, node.dev ?? mnt?.sb.dev ?? 1);
  put64(v, at + 8, node.ino);
  put64(v, at + 16, node.nlink);
  v.setUint32(at + 24, node.mode, true);
  // (its owner and group as the caller's user namespace numbers them; no one's, where it has no number for them)
  v.setUint32(at + 28, ns.parent ? shownIn(ns, node.uid) : node.uid, true);
  v.setUint32(at + 32, ns.parent ? shownIn(ns, node.gid, true) : node.gid, true);
  put64(v, at + 40, node.rdev ?? 0);
  put64(v, at + 48, size);
  put64(v, at + 56, 4096);
  // What it takes on a disk, in 512-byte units, as Linux's filesystems count it: whole 4 KiB blocks (a symlink's
  // target is kept in its inode, and takes none).
  put64(v, at + 64, node.isLink ? 0 : Math.ceil(size / 4096) * 8);
  // atime, mtime, ctime: as set (utimensat keeps nanoseconds), else the time of the last change.
  const times = (off: number, ms: number, ns: number | undefined) => {
    put64(v, at + off, Math.floor(ms / 1000));
    put64(v, at + off + 8, ns ?? Math.floor(ms % 1000) * 1e6);
  };
  times(72, node.atime ?? node.mtime, node.atimeNs);
  times(88, node.mtime, node.mtimeNs);
  times(104, node.ctime ?? node.mtime, undefined);
  const vm = p.memory?.mappedVm;
  if (vm) vm.userMemory(p).copyOut(N(address), STAT);
  else p.bytes.set(STAT, N(address));
  return 0;
}

const UTIME_NOW = (1 << 30) - 1, UTIME_OMIT = (1 << 30) - 2;
/** A directory entry's type (d_type) by its node's: DT_DIR, DT_LNK, DT_CHR, DT_FIFO, DT_SOCK; else DT_REG. */
const DT: Record<number, number> = {[S_IFDIR]: 4, [S_IFLNK]: 10, [S_IFCHR]: 2, [S_IFIFO]: 1, [S_IFSOCK]: 12};

/**
 * The file a time-setting call names (by its path from `dirfd`, or the descriptor itself: a NULL or empty path),
 * which the caller may set the times of: to now, one who owns it or may write it; to times it gives, its owner alone.
 */
function timed(p: Proc, dirfd: bigint, name: bigint, follow: boolean, now: boolean): Entry {
  const x = named(p, dirfd, name, follow, true);
  writable(x.mnt);
  if (!owns(p.cred, x.node) && !(now && may(p.cred, x.node, MAY.WRITE))) fail(now ? E.ACCES : E.PERM);
  return x.node;
}
const bothNow = (a: Time, m: Time): boolean => a === 'now' && m === 'now';

/** Set a file's access and modification times, each [seconds, nanoseconds], 'now' or 'omit'; its ctime is now. */
function setTimes(node: Entry, access: Time, modify: Time): number {
  const now = epoch();
  const at = (t: 'now' | [number, number]): [number, number] => t === 'now' ? [now, (now % 1000) * 1e6] : [t[0] * 1000 + Math.floor(t[1] / 1e6), t[1]];
  if (access !== 'omit') { const [ms, ns] = at(access); node.atime = ms; node.atimeNs = ns; }
  if (modify !== 'omit') { const [ms, ns] = at(modify); node.mtime = ms; node.mtimeNs = ns; }
  node.ctime = now;
  return 0;
}

/** Times from a struct timespec[2] (utimensat), with UTIME_NOW and UTIME_OMIT; none given is now for both. */
function timespecs(p: Proc, address: bigint): Time[] {
  if (!N(address)) return ['now', 'now'];
  return [0, 16].map((off): Time => {
    const s = Number(p.view.getBigInt64(N(address) + off, true)), ns = Number(p.view.getBigInt64(N(address) + off + 8, true));
    if (ns === UTIME_NOW) return 'now';
    if (ns === UTIME_OMIT) return 'omit';
    if (ns < 0 || ns >= 1e9) fail(E.INVAL);
    return [s, ns];
  });
}
/** Times from a struct timeval[2] (utimes, futimesat): microseconds. */
function timevals(p: Proc, address: bigint): Time[] {
  if (!N(address)) return ['now', 'now'];
  return [0, 16].map((off): Time => {
    const s = Number(p.view.getBigInt64(N(address) + off, true)), us = Number(p.view.getBigInt64(N(address) + off + 8, true));
    if (us < 0 || us >= 1e6) fail(E.INVAL);
    return [s, us * 1000];
  });
}

function describe(p: Proc, d: Description): Statted {
  // Something to stat for a descriptor without a node.
  if (d.node) return d.node;
  // A pipe is an inode of pipefs as on Linux (the N of /proc/PID/fd's pipe:[N]), each pipe its own: two pipes are never one
  // file to what compares them so (diff, cmp, cp: the same device and inode, the same file).
  if (d.kind === 'pipe-r' || d.kind === 'pipe-w' || d.kind === 'pipe-rw') return {mode: S_IFIFO | 0o600, dev: PIPEFS, ino: d.pipe?.id ?? 0, nlink: 1, uid: 0, gid: 0, mtime: epoch(), isFile: false, isDir: false, isLink: false};
  if (d.kind === 'socket') return net.stat(d);
  // The console: the terminal it is, /dev/pts/0 (fs.ts), so a stat of that name is the same file.
  return p.kernel.vfs.terminal as Statted | undefined ?? {mode: 0o020620, ino: 0, nlink: 1, uid: 0, gid: 0, rdev: 0x8800, mtime: epoch(), isFile: false, isDir: false, isLink: false};
}

/** A stat of what descriptor `d` has open into `st`. (The console is the terminal /dev/pts/0 names: on the same device as that name.) */
const statOpen = (p: Proc, d: Description, st: bigint): number => writeStat(p, st, describe(p, d), d.kind === 'console' ? p.kernel.terminals : d.mnt);

/**
 * A stat of what `name` leads to from `dirfd` into `st`: the node there; what a descriptor has open, where the name
 * is one's link under /proc (a pipe, a socket, the console, a file renamed over or removed since); or the errno,
 * negated.
 */
function statAt(p: Proc, dirfd: bigint, name: string, follow: boolean, st: bigint): number {
  const r = look(p, dirfd, name, follow ? WALK.FOLLOW : 0);
  if (typeof r === 'number') return -r;
  if (r.held !== undefined && (!r.node || (r.held as Description).kind === 'console')) return statOpen(p, r.held as Description, st);
  return r.node ? writeStat(p, st, r.node, r.mnt) : -E.NOENT;
}

/**
 * openat2(2): an open that says how its path is walked (walkHow), and is told what it may not ask rather than
 * having it passed over: a flag no kernel has, a mode where nothing is made, more than its three words that is not
 * nothing.
 */
function openat2(p: Proc, dirfd: bigint, address: bigint, how: number, size: number): number {
  if (size < 24) fail(E.INVAL);
  if (size > 4096) fail(E.TOOBIG);
  if (p.bytes.subarray(how + 24, how + size).some((b) => b !== 0)) fail(E.TOOBIG);
  const v = p.view, flags = v.getBigUint64(how, true), mode = v.getBigUint64(how + 8, true), resolve = v.getBigUint64(how + 16, true);
  const PATH = 0x200000, TMPFILE = 0x400000;
  if (flags & ~0x7fffc3n || resolve & ~0x3fn) fail(E.INVAL);
  const f = Number(flags), r = Number(resolve);
  if (f & PATH && f & ~(PATH | O.DIRECTORY | O.NOFOLLOW | O.CLOEXEC)) fail(E.INVAL);
  if (mode & ~0o7777n || (mode && !(f & (O.CREAT | TMPFILE)))) fail(E.INVAL);
  if (r & RESOLVE.BENEATH && r & RESOLVE.IN_ROOT) fail(E.INVAL);
  // (CACHED: only what is had without waiting; everything here is, but what an open makes or empties is not asked so)
  if (r & RESOLVE.CACHED && f & (O.CREAT | O.TRUNC | TMPFILE)) fail(E.AGAIN);
  return openAt(p, dirfd, address, flags, mode, r & ~RESOLVE.CACHED);
}
/** How openat2 has a path walked (its `resolve`): fs.ts WALK's rules, and one more (what is had without waiting). */
const RESOLVE = {...WALK, CACHED: 32};
const O_PATH = 0x200000;

/** Source callbacks finish before a caller commits inode or address-space effects. */
function materializeFor(p: Proc, file: File): void {
  const identity = p.readIdentity();
  try { file.materialize(); }
  finally { identity(); }
}
function truncateFor(p: Proc, file: File, length: number): void {
  // Preserve File.truncate's refusal order before running a source callback.
  if (!Number.isInteger(length) || length < 0) fail(E.INVAL);
  if (length > FILE_MOST) fail(E.FBIG);
  materializeFor(p, file);
  file.truncate(length);
}

function openAt(p: Proc, dirfd: bigint, address: bigint, flags: bigint, mode: bigint, resolve = 0): number {
  const f = N(flags), name = path(p, address), c = p.cred, bare = (f & O_PATH) !== 0;
  // The descriptor it will be is found before anything is looked at or changed, as Linux takes one before it walks the
  // path: with none left the open is EMFILE whatever it names, and nothing is made or emptied for it. (Before: found
  // last, after the file had been made or emptied.)
  let fd = p.fds.lowest();
  if (fd < 0) fail(E.MFILE);
  const install = (d: Description): number => p.fds.install(d, {fd, cloexec: !!(f & O.CLOEXEC)});
  // (a name to be made that must not be there is not looked through: a link there is in the way)
  const r = look(p, dirfd, name, resolve | (f & O.NOFOLLOW || (f & O.CREAT && f & O.EXCL) ? 0 : WALK.FOLLOW));
  if (typeof r === 'number') return -r;
  // What a descriptor has open, opened by its /proc name: the same pipe or terminal; a file or a directory afresh.
  const held = r.held as Description | undefined;
  const memory = !r.node && held?.node instanceof Memfd ? held.node : null;
  if (memory && resolve & (WALK.NO_XDEV | WALK.BENEATH | WALK.IN_ROOT)) fail(E.XDEV);
  if (p.memory?.mappedVm && ((held && held.kind !== 'file' && held.kind !== 'dir') ||
      (r.node && !(r.node instanceof File || r.node instanceof Dir)))) fail(E.OPNOTSUPP);
  if (held && !bare && (!r.node && !memory || held.kind === 'console' || held.kind.startsWith('pipe'))) return install(held);
  let node = r.node ?? memory, made = false;
  if (!node) {
    if (!(f & O.CREAT)) return -E.NOENT;
    if (ending(name).slash) fail(E.ISDIR);
    const dir = making(p, r);
    const file = owned(p, dir, new File(undefined, N(mode) & ~p.umask & 0o7777));
    dir.entries.set(r.name, node = file);
    p.kernel.noteWorkspaceFile?.(file, dir, r.up, p.ns.mnt);
    made = true;
  } else if ((f & O.CREAT) && (f & O.EXCL)) {
    fail(E.EXIST);
  }
  if (node instanceof Link && !bare) fail(E.LOOP);
  if ((f & O.DIRECTORY) && !node.isDir) fail(E.NOTDIR);
  const place = memory && held ? {path: held.path} : held && r.node ? {mnt: r.mnt, dir: held.dir, name: held.name} : {mnt: r.mnt, dir: r.parent, name: r.name};
  // Only a place in the tree is held (O_PATH): nothing of it is read or written through this, so nothing is asked.
  if (bare) return install(new Description(node.isDir ? 'dir' : node instanceof Device ? 'device' : 'file', {node, flags: f, ...place}));
  const access = f & 3, reads = access !== 1, writes = access !== 0 || (f & O.TRUNC) !== 0;
  if (!made) {
    // As Linux asks, in its order: a directory is not written; a device is one only from a mount that has devices;
    // its file system written to; the caller allowed by its mode; its mount written to.
    if (node.isDir && writes) fail(E.ISDIR);
    if (node instanceof Device && (r.mnt.flags & MNT.NODEV || r.mnt.sb.nodev)) fail(E.ACCES);
    const kept = !memory && (node.isFile || node.isDir);
    if (writes && kept && r.mnt.sb.readonly) fail(E.ROFS);
    if (!may(c, node, (reads ? MAY.READ : 0) | (writes ? MAY.WRITE : 0))) fail(E.ACCES);
    if (writes && kept) writable(r.mnt);
  }
  if (node instanceof Device) {
    if (node.none) fail(E.NXIO);
    // A devpts's ptmx (or the /dev/ptmx beside one): a new terminal, this its master. And one of its terminals, by number.
    if (node.rdev === 0x502) {
      const of = pty.instanceOf(r.mnt, r.parent) ?? fail(E.NXIO);
      return install(pty.openMaster(p, of.inst, of.mnt, f));
    }
    if (r.mnt.sb.kind === 'devpts' && node !== p.kernel.vfs.terminal) {
      const t = (r.mnt.sb.data as pty.Instance).ptys.get(node.rdev - 0x8800);
      if (!t || t.node !== node) return fail(E.IO);
      return install(pty.openSlave(p, t, r.mnt, f));
    }
    // The controlling terminal (/dev/tty): a terminal a program made, where the session has one; else the console,
    // as is the terminal the console is (/dev/pts/0), where it is one.
    if (node.rdev === 0x500 || node === p.kernel.vfs.terminal) {
      const own = node.rdev === 0x500 ? pty.controlling(p) : null;
      if (own) { const d = pty.openSlave(p, own, null, f | 0x100); d.path = '/dev/tty'; return install(d); }
      if (!p.kernel.console.interactive) fail(E.NXIO);
      return install(new Description('console', {flags: f & (3 | O.NONBLOCK), path: 'tty'}));
    }
  }
  const writing = (f & 3) !== 0;
  if (node instanceof File && (writing || memory) && (f & O.TRUNC)) {
    materializeFor(p, node);
    // A synchronous source may have installed another descriptor. Never let
    // install's replace semantics close it using the pre-callback candidate.
    fd = p.fds.lowest();
    if (fd < 0) fail(E.MFILE);
    node.truncate(0);
  }
  // A named pipe: read, write or both ends of the one pipe its opens share. As on Linux, a reader waits for a writer
  // and a writer for a reader, each there from the moment its open began (so two waiting opens meet); O_RDWR and a
  // non-blocking reader do not wait, and a non-blocking writer with no reader is ENXIO.
  if (node instanceof Fifo) {
    const me = p; // the process whose open waits (a retry may be made from elsewhere than its thread)
    node.pending ??= new Map();
    let d = node.pending.get(me);
    if (!d) {
      if (!node.pipe || (!node.pipe.readers && !node.pipe.writers)) node.pipe = new Pipe();
      const pipe = node.pipe;
      const access = f & 3, kind = access === 0 ? 'pipe-r' : access === 1 ? 'pipe-w' : 'pipe-rw';
      if (kind === 'pipe-w' && (f & O.NONBLOCK) && !pipe.readers) fail(E.NXIO);
      // What each side waits for is an open of the other since it began (Linux's r_counter and w_counter): a writer
      // that came, wrote and went while a reader waited still lets it go on, to what it wrote.
      d = new Description(kind, {pipe, flags: f & (3 | O.NONBLOCK), path: name, node, ...place});
      d.seen = {reads: pipe.readOpens, writes: pipe.writeOpens};
      if (kind !== 'pipe-w') pipe.readOpens++;
      if (kind !== 'pipe-r') pipe.writeOpens++;
    }
    const pipe = pipeOf(d), seen = d.seen ?? {reads: 0, writes: 0};
    const met = d.kind === 'pipe-rw' || (f & O.NONBLOCK) || (d.kind === 'pipe-r' ? pipe.writers || pipe.writeOpens !== seen.writes : pipe.readers || pipe.readOpens !== seen.reads);
    if (!met) { node.pending.set(me, d); pipe.changes++; p.kernel.dirty = true; throw new Wait(); }
    node.pending.delete(me);
    pipe.changes++;
    p.kernel.dirty = true;
    return install(d);
  }
  // /proc's files are read as they are when opened.
  if (node instanceof Made) node = node.snapshot();
  const kind = node.isDir ? 'dir' : node instanceof Device ? 'device' : 'file';
  // Where it is (/proc/self/fd's link to it): the mount it was found in, and the directory and name it was found by.
  return install(new Description(kind, {node, flags: f, ...place}));
}

/**
 * A read of the console by a process of a group behind the one in front:
 * SIGTTIN to its group (it stops), or EIO when that signal is ignored or
 * blocked, as a terminal does. Only where the console is a terminal.
 */
function background(p: Proc): boolean {
  const k = p.kernel;
  if (!k.console.interactive || p.sid !== k.tty.sid || p.pgid === k.tty.fg) return false;
  if (actionOf(p, SIG.TTIN).handler === 1n || p.task.mask & bit(SIG.TTIN)) fail(E.IO);
  for (const q of k.group(p.pgid)) send(k, q, SIG.TTIN, {code: SI.KERNEL});
  return true;
}

/** Bytes read from `d` into `into` at `at` (a view of guest memory, or a buffer readv scatters). */
function readTo(p: Proc, d: Description, into: Uint8Array, at: number, length: number, offset: number | null = null): number {
  if (d.flags & O_PATH) fail(E.BADF);
  if (length === 0) return 0;
  const nonblock = d.flags & O.NONBLOCK;
  switch (d.kind) {
    case 'console': {
      if (background(p)) throw new Wait();
      // null: nothing typed yet, so the call waits.
      const data = p.kernel.console.read(length);
      if (data === null) { if (nonblock) fail(E.AGAIN); throw new Wait(); }
      into.set(data, at);
      return data.length;
    }
    case 'pipe-r': case 'pipe-rw': {
      return readablePipe(d)?.readInto(into, at, length) ?? 0;
    }
    case 'eventfd': return readEvent(d, length, bytes => into.set(bytes, at));
    case 'device': {
      const data = deviceOf(d).readDevice(length);
      into.set(data, at);
      return data.length;
    }
    case 'file': {
      if ((d.flags & 3) === O.WRONLY) fail(E.BADF);
      const from = offset ?? d.offset;
      const identity = p.readIdentity(), revision = d.offsetRevision;
      const n = fileOf(d).readInto(from, into, at, length, () => {
        identity();
        if (d.offsetRevision !== revision) throw new ReadLifetimeError();
      });
      if (offset === null) d.offset += n;
      return n;
    }
    case 'dir': return fail(E.ISDIR);
    case 'socket': return net.read(p, d, into, at, length);
    case 'pty-m': case 'pty-s': return pty.read(p, d, into, at, length);
    case 'signalfd': return signalRead(p, d, into, at, length);
  }
  return fail(E.BADF);
}

/** The `length` bytes at `address` are the guest's own memory, all of them, or EFAULT (none asked for asks nothing of the address). */
function whole(p: Proc, address: number, length: number): void {
  if (length > 0 && !(address >= 0 && address + length <= p.bytes.length)) fail(E.FAULT);
}

const piped = (d: Description): boolean => d.kind === 'pipe-r' || d.kind === 'pipe-rw';
/** Where a process's addresses end (Linux's TASK_SIZE on x86-64): a span past it is no span at all (access_ok). */
const TASK_SIZE = 0x7ffffffff000;

/**
 * How much of the `length` bytes at `address` a read (`taking`) or a write of `d` may use, as Linux has it. All of
 * it, where it is the guest's memory. Of a span that runs off the memory's end, a file or a device reads or writes
 * the part inside (the call says how much: a short count); a pipe read takes what it holds if that much is inside;
 * anything else uses none of it (EFAULT before a byte is taken from a pipe, a socket or the console, which would be
 * lost, or put into one). A span that begins outside the memory is EFAULT; an empty one asks nothing of its address.
 */
function reach(p: Proc, d: Description, address: number, length: number, taking = false): number {
  if (length === 0) return 0;
  if (length < 0 || address + length > TASK_SIZE) fail(E.FAULT);
  const end = p.bytes.length;
  if (address >= 0 && address + length <= end) return length;
  if (taking && piped(d)) {
    // (Empty, it gives nothing and touches nothing: its end, or a wait, is said whatever the address.)
    const have = pipeOf(d).size;
    if (!have || (address >= 0 && address + Math.min(length, have) <= end)) return length;
  }
  if ((d.kind !== 'file' && d.kind !== 'device') || !(address >= 0 && address < end)) fail(E.FAULT);
  return end - address;
}

function readInto(p: Proc, d: Description, address: number, length: number, offset: number | null = null): number {
  const into = p.bytes;
  if (d.timer) {
    if (offset !== null) fail(offset < 0 ? E.INVAL : E.SPIPE);
    return readTimer(p, d, length, [[address, length]]);
  }
  // (All of it the guest's memory, as nearly always: nothing more is asked.)
  if (!(length > 0 && address >= 0 && address + length <= into.length)) length = reach(p, d, address, length, true);
  return readTo(p, d, into, address, length, offset);
}

function writeFileBytes(d: Description, file: File, data: Uint8Array, offset: number | null): number {
  const at = offset ?? (d.flags & O.APPEND ? file.size : d.offset);
  const written = file.write(at, data);
  if (offset === null && written) d.offset = at + written;
  return written;
}

/**
 * Write `data` to `d`. A pipe takes what fits; a writer finding it full
 * waits for a reader to make room (what it moved so far is the call's, in
 * state.done, and is its value if a handler interrupts it). A write of at
 * most PIPE_BUF bytes lands whole. With no reader left: SIGPIPE, and EPIPE.
 */
function writeData(p: Proc, d: Description, data: Uint8Array, offset: number | null = null): number {
  const length = data.length, nonblock = d.flags & O.NONBLOCK;
  if (d.flags & O_PATH) fail(E.BADF);
  if (d.timer) fail(offset === null ? E.INVAL : E.SPIPE);
  // What is written to a file made as it is read (/proc's, the cgroups') is told to what made it, whole.
  const of = d.kind === 'file' ? madeOf(d.node) : undefined;
  if (of?.put) { of.put(utf8(data)); return length; }
  switch (d.kind) {
    case 'console':
      // What shows it has not taken in what came before (a flood): the writer waits, as on a terminal.
      if (p.kernel.console.full?.()) { if (nonblock) fail(E.AGAIN); throw new Wait(); }
      p.kernel.say(d.path === 'stderr' ? 2 : 1, data.slice());
      return length;
    case 'pty-m': case 'pty-s': return pty.write(p, d, data);
    case 'pipe-w': case 'pipe-rw': {
      const pipe = pipeOf(d), s = p.call!.state;
      const done = s.done ?? 0;
      if (!pipe.readers) {
        send(p.kernel, p, SIG.PIPE, {code: SI.USER, pid: p.pid, uid: 0}, p.task);
        return done || fail(E.PIPE);
      }
      if (length <= PIPE_BUF && !pipe.fits(length)) {
        if (nonblock) fail(E.AGAIN);
        throw new Wait();
      }
      const wrote = done + pipe.write(data.subarray(done));
      if (wrote === length) return length;
      if (nonblock) return wrote || fail(E.AGAIN);
      // What it wrote may be what a reader waits for.
      if (wrote > done) p.kernel.dirty = true;
      s.done = wrote;
      throw new Wait();
    }
    case 'eventfd': {
      if (length < 8) fail(E.INVAL);
      return writeEvent(d, new DataView(data.buffer, data.byteOffset, 8).getBigUint64(0, true));
    }
    case 'device': return deviceOf(d).writeDevice(data);
    case 'socket': return net.write(p, d, data);
    case 'file': {
      if ((d.flags & 3) === 0) fail(E.BADF);
      const file = fileOf(d), identity = p.readIdentity(), revision = d.offsetRevision;
      try { file.materialize(); }
      finally { identity(); if (d.offsetRevision !== revision) throw new ReadLifetimeError(); }
      return writeFileBytes(d, file, data, offset);
    }
  }
  return fail(E.BADF);
}

/**
 * struct statfs for the file system `mnt` is a mount of (none: the root's), as large as the machine's storage is and
 * as free (machine.ts): its kind, and how it is mounted here (read-only, no devices, no programs: ST_*).
 */
function writeStatfs(p: Proc, buf: number, mnt: Mount | null): number {
  const BLOCK = 4096, m = p.kernel.machine, at = mnt ?? p.kernel.root.mnt;
  const s = m.storage() ?? {total: m.memory, free: Math.max(0, m.memory - p.kernel.memoryBytes())};
  const made = at.sb.kind === 'proc' || at.sb.kind === 'sysfs' || at.sb.kind === 'cgroup2' || at.sb.kind === 'devpts' || at.sb.kind === 'nsfs' || at.sb.kind === 'mqueue';
  const v = p.view, blocks = made ? 0n : BigInt(Math.floor(s.total / BLOCK)), free = made ? 0n : BigInt(Math.floor(s.free / BLOCK));
  const f = at.flags, atime = f & MNT.ATIME;
  const flags = 0x20 | (f & MNT.RDONLY || at.sb.readonly ? 1 : 0) | (f & MNT.NOSUID ? 2 : 0) | (f & MNT.NODEV ? 4 : 0) | (f & MNT.NOEXEC ? 8 : 0) |
    (atime === MNT.NOATIME ? 1024 : 0) | (f & MNT.NODIRATIME ? 2048 : 0) | (atime === 0 ? 4096 : 0) | (f & MNT.NOSYMFOLLOW ? 8192 : 0);
  p.bytes.fill(0, buf, buf + 120);
  v.setBigInt64(buf, BigInt(at.sb.magic), true); // f_type
  v.setBigInt64(buf + 8, BigInt(BLOCK), true); // f_bsize
  v.setBigUint64(buf + 16, blocks, true); // f_blocks
  v.setBigUint64(buf + 24, free, true); // f_bfree
  v.setBigUint64(buf + 32, free, true); // f_bavail
  v.setBigUint64(buf + 40, blocks, true); // f_files: an inode a block at most
  v.setBigUint64(buf + 48, free, true); // f_ffree
  v.setUint32(buf + 56, at.sb.dev, true); // f_fsid
  v.setBigInt64(buf + 64, 255n, true); // f_namelen
  v.setBigInt64(buf + 72, BigInt(BLOCK), true); // f_frsize
  v.setBigInt64(buf + 80, BigInt(flags), true); // f_flags
  return 0;
}

/**
 * fcntl's record locks: F_GETLK 5, F_SETLK 6, F_SETLKW 7, and the open file description's own (F_OFD_GETLK 36,
 * F_OFD_SETLK 37, F_OFD_SETLKW 38). None is kept here: every lock asked for is granted, and none is ever found in
 * the way. What is asked is read as Linux reads it all the same (a struct flock outside the memory EFAULT; a type or
 * a whence it does not know EINVAL; a lock to write on a descriptor not open to write EBADF), and F_GETLK answers:
 * nothing is in the way (F_UNLCK, the rest as it was). (Before: 0 with nothing read or written, so a F_GETLK came
 * back with the type it asked about, which says a lock is in the way.)
 */
function recordLock(p: Proc, d: Description, cmd: number, at: number): number {
  whole(p, at, 32);
  const v = p.view, type = v.getInt16(at, true), whence = v.getInt16(at + 2, true), ofd = cmd >= 36, asks = cmd === 5 || cmd === 36;
  if (ofd && v.getInt32(at + 24, true)) fail(E.INVAL);
  if (whence < 0 || whence > 2) fail(E.INVAL);
  const RD = 0, WR = 1, UN = 2;
  if (asks) {
    if (type !== RD && type !== WR && !(ofd && type === UN)) fail(E.INVAL);
    v.setInt16(at, UN, true);
    return 0;
  }
  if (type !== RD && type !== WR && type !== UN) fail(E.INVAL);
  if ((type === RD && (d.flags & 3) === O.WRONLY) || (type === WR && (d.flags & 3) === 0)) fail(E.BADF);
  return 0;
}

const NOTHING = new Uint8Array(0);
function writeFrom(p: Proc, d: Description, address: number, length: number, offset: number | null = null): number {
  const from = p.bytes;
  if (!(length > 0 && address >= 0 && address + length <= from.length)) length = reach(p, d, address, length);
  return writeData(p, d, length > 0 ? from.subarray(address, address + length) : NOTHING, offset);
}
function descriptor(p: Proc, fd: bigint): Description {
  return p.fds.get(N(fd)) ?? fail(E.BADF);
}

/**
 * The (base, length) pairs of an iovec array. A negative signed length is EINVAL; the returned lengths are clipped
 * to the call's budget. The existing regular-file path uses raw lengths for its per-span reach and short reads.
 */
function vectors(p: Proc, address: bigint, count: bigint, limit = MAX_RW_COUNT): [number, number][] {
  if (N(count) < 0 || N(count) > 1024) fail(E.INVAL);
  const out: [number, number][] = [];
  let left = limit;
  for (let k = 0; k < N(count); k++) {
    const at = N(address) + k * 16, length = p.view.getBigInt64(at + 8, true);
    if (length < 0n) fail(E.INVAL);
    const n = Math.min(Number(length), left);
    left -= n;
    out.push([Number(p.view.getBigUint64(at, true)), n]);
  }
  return out;
}
/** The most one read or write moves (Linux's MAX_RW_COUNT: INT_MAX rounded down to a page). */
const MAX_RW_COUNT = 0x7ffff000;

/** readv: one read for all of it (so a pipe or the console waits once), scattered. */
function readv(p: Proc, d: Description, address: bigint, count: bigint, offset: number | null = null): number {
  if (d.timer && N(count) > 0 && N(count) <= 1024 && N(address) < 4096) fail(E.FAULT);
  if (d.kind === 'file') {
    // Take in the whole descriptor array before the first output, as readv can overwrite a later iovec.
    // Keep the lengths that readInto used before: clamp neither reach nor short reads here.
    const parts = vectors(p, address, count, Infinity);
    let total = 0, at = offset;
    for (const [base, length] of parts) {
      let n: number;
      try { n = readInto(p, d, base, length, at); }
      catch (e) { if (total && e instanceof FsError && e.errno === E.FAULT) break; throw e; }
      if (at !== null) at += n;
      total += n;
      if (n < length) break;
    }
    return total;
  }
  const parts = vectors(p, address, count), total = parts.reduce((n, [, l]) => n + l, 0);
  if (d.kind === 'device') {
    let at = offset;
    return iov(p, address, count, (b, l) => { const n = readInto(p, d, b, l, at); if (at !== null) at += n; return n; });
  }
  if (d.timer) {
    if (offset !== null) fail(offset < 0 ? E.INVAL : E.SPIPE);
    return total ? readTimer(p, d, total, parts) : 0;
  }
  // What it will be put in is the guest's memory before anything is taken: what a pipe or a socket gave up and could
  // not be put there would be lost. Every part; of a pipe's read, as far as what the pipe holds reaches (Linux's).
  const pipe = piped(d) ? pipeOf(d) : null;
  const available = pipe ? Math.min(total, pipe.size) : total;
  let need = available;
  for (const [b, l] of parts) { if (need <= 0) break; const k = Math.min(l, need); whole(p, b, k); need -= k; }
  const most = Math.min(available, 1 << 20);
  if (pipe) {
    if (d.flags & O_PATH) fail(E.BADF);
    if (!total || !readablePipe(d, pipe)) return 0;
    // As before, validate the entire available prefix before taking any byte, even at the per-call cap.
    // The iovec snapshot remains independent of output addresses, which may overwrite the descriptor array.
    return pipe.readIntoRanges(p.bytes, parts, most);
  }
  // (No more is taken at once than such a one holds.)
  const buf = new Uint8Array(most);
  const n = readTo(p, d, buf, 0, most);
  let at = 0;
  for (const [b, l] of parts) { if (at >= n) break; const k = Math.min(l, n - at); p.bytes.set(buf.subarray(at, at + k), b); at += k; }
  return n;
}

/** writev: what the vectors hold, as one write (a pipe takes it whole or waits, as Linux does). */
function writev(p: Proc, d: Description, address: bigint, count: bigint, offset: number | null = null): number {
  const table = N(address), view = offset === null && N(count) === 2 && table >= 0 ? p.view : null;
  let parts: [number, number][];
  if (view) {
    // Import the complete table in order, on inline and Worker-backed guests,
    // before touching a file or calling a loader. The syscall does not yield
    // or grow guest memory during these reads. Even an empty lane has a base.
    const raw0 = Number(view.getBigInt64(table + 8, true));
    if (raw0 < 0) fail(E.INVAL);
    const n0 = Math.min(raw0, MAX_RW_COUNT);
    const b0 = Number(view.getBigUint64(table, true));
    const raw1 = Number(view.getBigInt64(table + 24, true));
    if (raw1 < 0) fail(E.INVAL);
    const n1 = Math.min(raw1, MAX_RW_COUNT - n0);
    const b1 = Number(view.getBigUint64(table + 16, true));
    const file = d.node;
    if (d.kind === 'file' && file instanceof File && Object.getPrototypeOf(file) === File.prototype &&
        (d.flags & 3) && !(d.flags & O_PATH) && !d.timer && !('of' in file)) {
      // Linux validates the original user address range of every imported span
      // before clipping or moving data, even if the eventual length is zero.
      // TASK_SIZE fits exactly in Number; an in-range but unmapped address is
      // a later copy fault, not a failed address-range check.
      if (b0 > TASK_SIZE - raw0 || b1 > TASK_SIZE - raw1) fail(E.FAULT);
      // A shared or resizable source still takes the staged payload path.
      if ((n0 > 0) !== (n1 > 0) && view.buffer instanceof ArrayBuffer && !view.buffer.resizable) {
        const from = p.bytes;
        if (file.canBorrowWriteBytes(from)) {
          const base = n0 ? b0 : b1, n = reach(p, d, base, n0 || n1);
          return writeFileBytes(d, file, from.subarray(base, base + n), null);
        }
      }
    }
    parts = [[b0, n0], [b1, n1]];
  } else {
    parts = vectors(p, address, count);
  }
  const total = parts.reduce((n, [, l]) => n + l, 0);
  // What each part reaches is gathered before anything is written: a part outside the memory is EFAULT with nothing
  // written, but for a file, which takes what came before it and as much of it as is inside (a short count), as
  // Linux's does.
  for (const [b, l] of parts) if (d.kind !== 'file' && d.kind !== 'device') whole(p, b, l);
  const buf = new Uint8Array(total);
  let at = 0;
  for (const [b, l] of parts) {
    if (!l) continue;
    let n: number;
    try { n = reach(p, d, b, l); } catch (e) { if (at && e instanceof FsError && e.errno === E.FAULT) break; throw e; }
    buf.set(p.bytes.subarray(b, b + n), at);
    at += n;
    if (n < l) break;
  }
  return writeData(p, d, at < total ? buf.subarray(0, at) : buf, offset);
}
function iov(p: Proc, address: bigint, count: bigint, each: (base: number, length: number) => number): number {
  let total = 0;
  for (let k = 0; k < N(count); k++) {
    const at = N(address) + k * 16;
    const base = Number(p.view.getBigUint64(at, true)), length = Number(p.view.getBigUint64(at + 8, true));
    // A part outside the memory after some went: what went is the call's (a short count); with none gone, EFAULT.
    let n: number;
    try { n = each(base, length); } catch (e) { if (total && e instanceof FsError && e.errno === E.FAULT) break; throw e; }
    total += n;
    if (n < length) break;
  }
  return total;
}

function remove(p: Proc, dirfd: bigint, address: bigint, directory: boolean): number {
  // What is taken away is a name in a folder: "." and ".." name none (as Linux: rmdir of "." EINVAL, of ".."
  // ENOTEMPTY, unlink of either EISDIR), and a slash after the name says a folder, without following a link there.
  const whole = path(p, address), end = ending(whole);
  // (The way to it is walked first: through a file, or a name not there, is said before what "." cannot be.)
  if (end.dot) { at(p, dirfd, whole, false); fail(directory ? (end.dot === 1 ? E.INVAL : E.NOTEMPTY) : E.ISDIR); }
  const r = at(p, dirfd, end.bare, false), node = r.node, dir = r.parent;
  if (directory) {
    if (!(node instanceof Dir)) return fail(E.NOTDIR);
  } else if (node.isDir) {
    fail(E.ISDIR);
  } else if (end.slash) {
    fail(E.NOTDIR);
  }
  taking(p, r);
  // (what something is mounted on, here, is not taken from under it; nor is the root itself)
  if (r.mnt !== r.up) fail(E.BUSY);
  if (dir instanceof Listing) { dir.rmdir!(r.name); return 0; }
  if (node instanceof Dir && node.entries.size) fail(E.NOTEMPTY);
  uncover(node);
  dir.entries.delete(r.name);
  unlinked(dir, node);
  return 0;
}

/** `node`'s name in `dir` gone: one link fewer (none, for a directory, and one fewer for its parent's ..), as fstat
 * on what a process still holds open of it says. */
function unlinked(dir: Dir, node: Entry): void {
  if (node.isDir) { node.nlink = 0; dir.nlink--; } else if (node.nlink > 0) node.nlink--;
}

function makeDir(p: Proc, dirfd: bigint, address: bigint, mode: bigint): number {
  const r = look(p, dirfd, path(p, address), 0);
  if (typeof r === 'number') return fail(r);
  if (r.node) fail(E.EXIST);
  const up = r.parent;
  // (a directory of the cgroups made is a cgroup made)
  if (up instanceof Listing && up.mkdir) {
    writable(r.up);
    if (!may(p.cred, up, MAY.WRITE | MAY.EXEC)) fail(E.ACCES);
    up.mkdir(r.name, N(mode) & ~p.umask & 0o7777);
    return 0;
  }
  const dir = making(p, r);
  dir.entries.set(r.name, owned(p, dir, new Dir(N(mode) & ~p.umask & 0o7777)));
  dir.nlink++;
  return 0;
}

/** renameat2's flags: do not replace what is there; swap the two; (leave a whiteout: an overlay's, not made here). */
const RENAME = {NOREPLACE: 1, EXCHANGE: 2, WHITEOUT: 4};

/** Whether `dir` is `under` or lies anywhere beneath it. */
function within(under: Dir, dir: Dir): boolean {
  if (under === dir) return true;
  for (const e of under.entries.values()) if (e instanceof Dir && within(e, dir)) return true;
  return false;
}

/**
 * rename, renameat and renameat2. Everything that refuses it is looked at before anything is changed, as Linux
 * looks: a rename refused leaves both names, their links and what is open of them as they were. Then one change:
 * the name moved over what was there (gone), or with EXCHANGE the two swapped.
 */
function rename(p: Proc, olddir: bigint, oldaddr: bigint, newdir: bigint, newaddr: bigint, flags = 0n): number {
  const f = N(flags);
  if (f & ~(RENAME.NOREPLACE | RENAME.EXCHANGE | RENAME.WHITEOUT)) fail(E.INVAL);
  if (f & RENAME.EXCHANGE && f & (RENAME.NOREPLACE | RENAME.WHITEOUT)) fail(E.INVAL);
  if (f & RENAME.WHITEOUT) fail(E.INVAL);
  // A name in a folder moved to a name in a folder: "." and ".." name none (EBUSY, as Linux), and a slash after
  // either name says a folder (ENOTDIR for a file moved, or moved to such a name), a link there not followed.
  const oldPath = path(p, oldaddr), newPath = path(p, newaddr), old = ending(oldPath), next = ending(newPath);
  if (old.dot) { at(p, olddir, oldPath, false); fail(E.BUSY); }
  if (next.dot) { at(p, newdir, newPath, false); fail(E.BUSY); }
  const from = at(p, olddir, old.bare, false), node = from.node;
  const found = look(p, newdir, next.bare, 0);
  const to = typeof found === 'number' ? fail(found) : found;
  const there = to.node;
  if ((old.slash || next.slash) && !node.isDir) fail(E.NOTDIR);
  // From one mount to another it is not a rename (EXDEV); what something is mounted on stays where it is (EBUSY).
  if (from.up !== to.up) fail(E.XDEV);
  if (from.mnt !== from.up || to.mnt !== to.up) fail(E.BUSY);
  taking(p, from);
  if (there) taking(p, to as Found & {node: Entry});
  else { if (to.parent.lies === false) fail(E.NOENT); if (to.parent instanceof Listing) fail(to.parent.refuses); if (!may(p.cred, to.parent, MAY.WRITE | MAY.EXEC)) fail(E.ACCES); }
  // (a directory moved to another has its ".." written: it is itself written to)
  if (node.isDir && from.parent !== to.parent && !may(p.cred, node, MAY.WRITE)) fail(E.ACCES);
  // A directory is never put into itself or under itself, nor swapped with one it holds: it would hold itself and
  // be reached from nowhere.
  if (node instanceof Dir && within(node, to.parent)) fail(E.INVAL);
  if (f & RENAME.EXCHANGE) {
    if (!there) return fail(E.NOENT);
    if (there instanceof Dir && within(there, from.parent)) fail(E.INVAL);
    if (there === node) return 0;
    from.parent.entries.set(from.name, there);
    to.parent.entries.set(to.name, node);
    // A directory's .. is a link to where it lies: each parent counts the directories it holds.
    if (from.parent !== to.parent && node.isDir !== there.isDir) {
      const [gains, loses] = node.isDir ? [to.parent, from.parent] : [from.parent, to.parent];
      gains.nlink++;
      loses.nlink--;
    }
    return 0;
  }
  if (there && f & RENAME.NOREPLACE) fail(E.EXIST);
  if (there === node) return 0; /* the same file by two names: nothing changes */
  if (there) {
    if (node.isDir && !(there instanceof Dir)) fail(E.NOTDIR);
    if (!node.isDir && there instanceof Dir) fail(E.ISDIR);
    // (A directory that holds the one moved is not empty: ENOTEMPTY, as Linux says of rename("a/b", "a").)
    if (there instanceof Dir && there.entries.size) fail(E.NOTEMPTY);
  }
  from.parent.entries.delete(from.name);
  if (there) { uncover(there); unlinked(to.parent, there); }
  to.parent.entries.set(to.name, node);
  if (node.isDir && from.parent !== to.parent) { from.parent.nlink--; to.parent.nlink++; }
  return 0;
}

/** Resolve the guest link itself, with the usual directory and procfs checks. */
function readlinkTarget(p: Proc, dirfd: bigint, name: string): string | number {
  const r = look(p, dirfd, name, 0);
  if (typeof r === 'number') return -r;
  const node = r.node;
  if (!node) return -E.NOENT;
  if (!(node instanceof Link)) return -E.INVAL;
  return node.target;
}

/** What a link holds; else its errno, given back (realpath asks it of each name on the way). */
function readlink(p: Proc, dirfd: bigint, address: bigint, buf: bigint, size: bigint): number {
  const target = readlinkTarget(p, dirfd, path(p, address));
  if (typeof target === 'number') return target;
  const bytes = enc.encode(target).subarray(0, N(size));
  p.bytes.set(bytes, N(buf));
  return bytes.length;
}

function getdents(p: Proc, fd: bigint, buf: bigint, count: bigint): number {
  const d = descriptor(p, fd);
  if (d.kind !== 'dir') fail(E.NOTDIR);
  const user = p.memory?.mappedVm?.userMemory(p);
  if (user && d.flags & O_PATH) fail(E.BADF);
  const table = p.fds, offset = d.offset, after = d.after;
  const dir = dirOf(d);
  // Linux leaves the order unspecified; name order keeps listings readable. Where it goes on from is the name it gave
  // last (d.after), not how many it gave, so one removed or added meanwhile moves none of the others: each there all
  // along is given once (rm -r removes what it reads as it reads).
  const names = dir.namesAfter(after);
  const address = N(buf), asked = user ? mapCopyCount(count) : N(count);
  const output = user ? new Uint8Array(user.prefix(address, asked, 'write')) : p.bytes;
  const view = user ? new DataView(output.buffer) : p.view;
  const start = user ? 0 : address, end = Math.min(start + asked, output.length);
  let at = start, nextOffset = offset, nextAfter = after;
  for (;;) {
    const dot = nextOffset < 2;
    const name = dot ? (nextOffset ? '..' : '.') : names.next().value;
    if (name === undefined) break;
    const node = dot ? dir : dir.entries.get(name);
    if (!node) break;
    const bytes = enc.encode(name);
    const reclen = (19 + bytes.length + 1 + 7) & ~7;
    if (at + reclen > end) {
      // Not one put: the room it gave is too small for the next (EINVAL), or was enough and is not its memory (EFAULT).
      if (at === start) fail(reclen > asked ? E.INVAL : E.FAULT);
      break;
    }
    view.setBigUint64(at, BigInt(node.ino), true);
    view.setBigInt64(at + 8, BigInt(++nextOffset), true);
    view.setUint16(at + 16, reclen, true);
    view.setUint8(at + 18, DT[node.type] ?? 8);
    output.set(bytes, at + 19);
    output.fill(0, at + 19 + bytes.length, at + reclen);
    at += reclen;
    if (!dot) nextAfter = name;
  }
  if (user) {
    if (p.fds !== table || table.get(N(fd)) !== d || d.closed || d.offset !== offset || d.after !== after) throw new ReadLifetimeError();
    if (at) user.copyOut(address, output.subarray(0, at));
  }
  d.offset = nextOffset;
  d.after = nextAfter;
  return at - start;
}

/**
 * access, faccessat, faccessat2: whether the node is there (F_OK) and may be read, written, run (R_OK 4, W_OK 2,
 * X_OK 1) by who the caller really is (its real ids, with its capabilities only where that one is root), or, with
 * AT_EACCESS, by who it is in effect. Written, only where its mount is written to (EROFS).
 */
function access(p: Proc, dirfd: bigint, address: bigint, mode: bigint, flags = 0n): number {
  const m = N(mode), f = N(flags);
  if (m & ~7) fail(E.INVAL);
  if (f & ~(AT.SYMLINK_NOFOLLOW | AT_EACCESS | AT.EMPTY_PATH)) fail(E.INVAL);
  let c = p.cred;
  if (!(f & AT_EACCESS) && (c.uid !== c.fsuid || c.gid !== c.fsgid || c.effective !== c.permitted)) {
    c = c.with({fsuid: c.uid, fsgid: c.gid, effective: c.uid === idOf(c.ns, 0) ? c.permitted : 0n});
  }
  const name = !address && (f & AT.EMPTY_PATH) ? '' : p.cstring(N(address));
  let x: {mnt: Mount | null; node: Entry};
  if (f & AT.EMPTY_PATH && !name) x = byDescriptor(p, dirfd);
  else {
    if (!name) fail(E.NOENT);
    const from = name.charCodeAt(0) === 47 ? p.fs.root : base(p, dirfd);
    const r = walk({root: p.fs.root, cred: c}, name, from, f & AT.SYMLINK_NOFOLLOW ? 0 : WALK.FOLLOW);
    if (typeof r === 'number') return -r;
    if (!r.node) return r.held !== undefined ? 0 : -E.NOENT;
    x = {mnt: r.mnt, node: r.node};
  }
  if (!m) return 0;
  if (!may(c, x.node, m)) fail(E.ACCES);
  if (m & 2 && (x.node.isFile || x.node.isDir || x.node.isLink)) writable(x.mnt);
  return 0;
}
const AT_EACCESS = 0x200;

// ---- extended attributes ----
//
// Kept with each node while this kernel runs, as tmpfs keeps them: names in the namespaces Linux has (user.,
// trusted., security., system.), values of up to 64 KiB, XATTR_CREATE and XATTR_REPLACE, a size of 0 asking how
// large. A pipe or socket has none and takes none (ENODATA, EOPNOTSUPP); a link takes no user. attribute (EPERM).

const XATTR = {CREATE: 1, REPLACE: 2, NAME_MOST: 255, VALUE_MOST: 65536};
/** What attributes are kept on: a node, or NONE. */
interface Attributed { xattrs?: Map<string, Uint8Array> | null; readonly isLink: boolean; readonly takesNone?: boolean }
const xnode = (p: Proc, name: bigint, follow: boolean): Entry => at(p, BigInt(AT_FDCWD), path(p, name), follow).node;
/** What a descriptor with no node has (a pipe's, a socket's): no attributes, and room for none. */
const NONE: Attributed = {xattrs: null, isLink: false, takesNone: true};
const xnodeOf = (p: Proc, fd: bigint): Attributed => descriptor(p, fd).node ?? NONE;
function xname(p: Proc, at: bigint): string {
  const name = p.cstring(N(at));
  if (!name || name.length > XATTR.NAME_MOST) fail(E.RANGE);
  if (!/^(user|trusted|security|system)\./.test(name)) fail(E.OPNOTSUPP);
  return name;
}
function setXattr(p: Proc, node: Attributed, at: bigint, value: bigint, size: bigint, flags: bigint): number {
  const name = xname(p, at), n = N(size), f = N(flags);
  if (n < 0 || n > XATTR.VALUE_MOST) fail(E.TOOBIG);
  if (f & ~(XATTR.CREATE | XATTR.REPLACE)) fail(E.INVAL);
  if (node.takesNone) fail(E.OPNOTSUPP);
  if (node.isLink && name.startsWith('user.')) fail(E.PERM);
  const all = (node.xattrs ??= new Map());
  if ((f & XATTR.CREATE) && all.has(name)) fail(E.EXIST);
  if ((f & XATTR.REPLACE) && !all.has(name)) fail(E.NODATA);
  all.set(name, p.bytes.slice(N(value), N(value) + n));
  return 0;
}
function getXattr(p: Proc, node: Attributed, at: bigint, value: bigint, size: bigint): number {
  const v = node.xattrs?.get(xname(p, at)) ?? fail(E.NODATA);
  if (N(size) === 0) return v.length;
  if (N(size) < v.length) fail(E.RANGE);
  p.bytes.set(v, N(value));
  return v.length;
}
function listXattr(p: Proc, node: Attributed, list: bigint, size: bigint): number {
  const names = enc.encode([...(node.xattrs?.keys() ?? [])].map((k) => `${k}\0`).join(''));
  if (N(size) === 0) return names.length;
  if (N(size) < names.length) fail(E.RANGE);
  p.bytes.set(names, N(list));
  return names.length;
}
function removeXattr(p: Proc, node: Attributed, at: bigint): number {
  const name = xname(p, at);
  if (!node.xattrs?.delete(name)) fail(E.NODATA);
  return 0;
}

/**
 * mknod: a named pipe, a socket's name or an empty regular file where nothing is; or a device node, by one who may
 * make them (CAP_MKNOD, in the first user namespace: a device is the machine's). What stands behind a device's
 * number is fs.ts's to say: a node whose number nothing stands behind is made, and is no device when opened.
 */
function makeNode(p: Proc, dirfd: bigint, address: bigint, mode: bigint, dev: bigint): number {
  const m = N(mode), perm = m & ~p.umask & 0o7777, type = m & S_IFMT;
  if (type === S_IFDIR) fail(E.PERM);
  if (type !== 0 && type !== S_IFREG && type !== S_IFIFO && type !== S_IFSOCK && type !== S_IFCHR && type !== S_IFBLK) fail(E.INVAL);
  const r = look(p, dirfd, path(p, address), 0);
  if (typeof r === 'number') return fail(r);
  const dir = making(p, r);
  if ((type === S_IFCHR || type === S_IFBLK) && !capable(p.cred, CAP.MKNOD)) fail(E.PERM);
  let node: File | Fifo | SocketName | Device;
  switch (type) {
    case 0: case S_IFREG: node = new File(undefined, perm); break;
    case S_IFIFO: node = new Fifo(perm); break;
    case S_IFSOCK: node = new SocketName(perm); break;
    default: {
      // Linux encodes the major number above the low byte of the minor number.
      const d = Number(BigInt.asUintN(64, dev));
      const rdev = ((d >>> 8) & 0xfff) << 8 | (d & 0xff) | ((Math.floor(d / 4096) & 0xfff00) << 8);
      node = device(rdev, perm, type === S_IFBLK);
    }
  }
  dir.entries.set(r.name, owned(p, dir, node));
  if (node instanceof File) p.kernel.noteWorkspaceFile?.(node, dir, r.up, p.ns.mnt);
  return 0;
}

function pipe(p: Proc, address: bigint, flags: bigint): number {
  const user = p.memory?.mappedVm?.userMemory(p), at = N(address);
  const mode = Number(BigInt.asUintN(32, flags));
  if (user && mode & ~(O.CLOEXEC | O.NONBLOCK)) fail(E.INVAL);
  // Both its descriptors are found before the pipe is made: with fewer than two left it is EMFILE and nothing is left
  // behind, as Linux has it. (Before: -1 was written for each end there was no descriptor for and the call said 0;
  // with one left, the reading end was made and kept.)
  const r = p.fds.lowest(), w = r < 0 ? -1 : p.fds.lowest(r + 1);
  if (w < 0) fail(E.MFILE);
  // And where they are to be told is the guest's memory, or EFAULT with nothing made.
  if (user) {
    if (user.prefix(at, 8, 'write') !== 8) fail(E.FAULT);
  } else whole(p, at, 8);
  const pipe = new Pipe();
  const cloexec = !!(mode & O.CLOEXEC), nonblock = mode & O.NONBLOCK;
  p.fds.install(new Description('pipe-r', {pipe, flags: nonblock}), {fd: r, cloexec});
  p.fds.install(new Description('pipe-w', {pipe, flags: O.WRONLY | nonblock}), {fd: w, cloexec});
  if (user) {
    const bytes = new Uint8Array(8), view = new DataView(bytes.buffer);
    view.setInt32(0, r, true);
    view.setInt32(4, w, true);
    user.copyOut(at, bytes);
  } else {
    p.view.setInt32(at, r, true);
    p.view.setInt32(at + 4, w, true);
  }
  return 0;
}

function readablePipe(d: Description, pipe = pipeOf(d)): Pipe | null {
  if (pipe.size) return pipe;
  if (!pipe.writers) return null;
  if (d.flags & O.NONBLOCK) fail(E.AGAIN);
  throw new Wait();
}

const POLL = {IN: 1, PRI: 2, OUT: 4, ERR: 8, HUP: 0x10, NVAL: 0x20, RDNORM: 0x40, RDBAND: 0x80, WRNORM: 0x100, WRBAND: 0x200, RDHUP: 0x2000};

/**
 * What `d` is ready for now, as poll's bits. Files are always ready; a pipe
 * is readable with data (or no writer left: POLLHUP) and writable with room
 * (no reader left: POLLERR); the console is readable when it says so
 * (console.ready), or at its end.
 */
function readiness(p: Proc, d: Description): number {
  let r;
  switch (d.kind) {
    case 'pipe-r': { const pipe = pipeOf(d); r = (pipe.size ? POLL.IN : 0) | (pipe.writers ? 0 : POLL.HUP); break; }
    case 'pipe-w': { const pipe = pipeOf(d); r = pipe.readers ? (pipe.writable ? POLL.OUT : 0) : POLL.ERR; break; }
    case 'pipe-rw': { const pipe = pipeOf(d); r = (pipe.size ? POLL.IN : 0) | (pipe.writable ? POLL.OUT : 0); break; }
    case 'console': r = (p.kernel.console.ready?.() ? POLL.IN : 0) | POLL.OUT; break;
    case 'eventfd': { const e = counterOf(d); r = (e.count ? POLL.IN : 0) | (e.count < 0xfffffffffffffffen ? POLL.OUT : 0); break; }
    case 'epoll': r = epollReady(p, d, 1).length ? POLL.IN : 0; break;
    case 'socket': r = net.ready(d); break;
    case 'pty-m': case 'pty-s': r = pty.ready(d); break;
    case 'timerfd': return d.timer?.ready() ? POLL.IN : 0;
    case 'signalfd': r = signalReady(p, d) ? POLL.IN : 0; break;
    default: r = POLL.IN | POLL.OUT;
  }
  if (r & POLL.IN) r |= POLL.RDNORM;
  if (r & POLL.OUT) r |= POLL.WRNORM;
  return r;
}

/** A counter that moves whenever `d`'s readiness may have (epoll's edge). */
const changes = (p: Proc, d: Description): number => (d.kind === 'socket' ? net.changes(d) : d.pty?.changes ?? d.pipe?.changes ?? d.event?.changes ?? d.timer?.changes ?? (d.kind === 'console' ? p.kernel.inputs ?? 0 : 0));

/** The calling thread's mask is `set` while the call waits (ppoll, pselect6, epoll_pwait), as rt_sigsuspend does. */
function swapMask(p: Proc, address: number): void {
  const s = p.call!.state, t = p.task;
  if (!address || s.swapped) return;
  const bytes = p.memory?.mappedVm?.userMemory(p).copyIn(address, 8);
  const mask = bytes ? new DataView(bytes.buffer).getBigUint64(0, true) : p.view.getBigUint64(address, true);
  s.swapped = true;
  t.savedMask = t.mask;
  t.mask = mask & ~UNBLOCKABLE;
  // One it lets through that is pending already interrupts the call at once.
  if (deliverable(t)) fail(E.INTR);
}

/** The call is done without a handler: its mask is as before. */
function restoreMask(p: Proc): void {
  const s = p.call!.state, t = p.task;
  if (s.swapped && t.savedMask !== null) { t.mask = t.savedMask; t.savedMask = null; }
}

/** Wait for a timeout of `ms` (null: none) from the first time the call was made; true once it is over. */
function timedOut(p: Proc, ms: number | null): boolean {
  const s = p.call!.state;
  if (s.deadline === undefined && ms !== null) s.deadline = steady() + ms;
  return s.deadline !== undefined && steady() >= s.deadline;
}

/** poll/ppoll. With nothing ready and a timeout other than 0 the call waits, like a blocking read. */
function poll(p: Proc, address: bigint, count: bigint, timeout: number, mask = 0): number {
  const at = N(address), n = N(count);
  if (n < 0 || n > 1024) fail(E.INVAL);
  const user = p.memory?.mappedVm?.userMemory(p);
  try {
    const entries = user?.copyIn(at, n * 8);
    const view = entries ? new DataView(entries.buffer) : p.view, from = entries ? 0 : at;
    swapMask(p, mask);
    let ready = 0;
    for (let i = 0; i < n; i++) {
      const slot = from + i * 8;
      const fd = view.getInt32(slot, true), events = view.getInt16(slot + 4, true);
      let revents = 0;
      if (fd >= 0) {
        const d = p.fds.get(fd);
        revents = d ? readiness(p, d) & (events | POLL.ERR | POLL.HUP) : POLL.NVAL;
      }
      view.setInt16(slot + 6, revents, true);
      if (revents) ready++;
    }
    if (ready || timeout === 0 || timedOut(p, timeout < 0 ? null : timeout)) {
      if (user && entries) {
        // Validate every result before publishing any. The fd and requested
        // event fields are input only, even when another thread shares them.
        for (let i = 6; i < entries.length; i += 8) if (user.prefix(at + i, 2, 'write') !== 2) fail(E.FAULT);
        for (let i = 6; i < entries.length; i += 8) user.copyOut(at + i, entries.subarray(i, i + 2));
      }
      restoreMask(p);
      return ready;
    }
  } catch (error) {
    restoreMask(p);
    throw error;
  }
  throw new Wait();
}

/** select/pselect6 over fd_sets of `nfds` bits; the sets are rewritten to what is ready. */
function select(p: Proc, nfds: bigint, sets: bigint[], timeout: number, mask = 0): number {
  const n = N(nfds);
  if (n < 0 || n > 1024) fail(E.INVAL);
  swapMask(p, mask);
  const words = Math.ceil(n / 64), v = p.view;
  const read = (at: number): bigint[] => Array.from({length: words}, (_, k) => (at ? v.getBigUint64(at + k * 8, true) : 0n));
  const want = sets.map((a) => read(N(a)));
  const got = want.map((): bigint[] => new Array<bigint>(words).fill(0n));
  let ready = 0;
  for (let fd = 0; fd < n; fd++) {
    const w = BigInt(fd % 64), k = fd >> 6, asked = want.map((set) => (set[k] >> w) & 1n);
    if (!asked.some((x) => x)) continue;
    const r = readiness(p, p.fds.get(fd) ?? fail(E.BADF));
    const is = [r & (POLL.IN | POLL.HUP | POLL.ERR), r & (POLL.OUT | POLL.ERR), r & POLL.PRI];
    for (let s = 0; s < 3; s++) if (asked[s] && is[s]) { got[s][k] |= 1n << w; ready++; }
  }
  if (ready || timeout === 0 || timedOut(p, timeout < 0 ? null : timeout)) {
    sets.forEach((a, s) => { if (N(a)) got[s].forEach((word, k) => v.setBigUint64(N(a) + k * 8, word, true)); });
    restoreMask(p);
    return ready;
  }
  throw new Wait();
}

// ---- epoll ----

const EPOLL = {ET: 1 << 31, ONESHOT: 1 << 30};

/** What `ep` (an epoll description) has ready now, up to `max`: [{events, data, entry}]. */
function epollReady(p: Proc, ep: Description, max: number): {events: number; data: bigint; entry: Interest; fd: number}[] {
  const out: {events: number; data: bigint; entry: Interest; fd: number}[] = [];
  for (const [fd, e] of interestOf(ep)) {
    if (out.length >= max) break;
    if (e.off || e.desc.closed) continue;
    const r = readiness(p, e.desc) & (e.events | POLL.ERR | POLL.HUP);
    if (!r) continue;
    // Edge-triggered: once for each change since it was last said.
    if (e.events & EPOLL.ET && e.seen === changes(p, e.desc)) continue;
    out.push({events: r, data: e.data, entry: e, fd});
  }
  return out;
}

function epollCtl(p: Proc, epfd: bigint, op: bigint, fd: bigint, event: bigint): number {
  const ep = descriptor(p, epfd);
  if (ep.kind !== 'epoll') fail(E.INVAL);
  const interest = interestOf(ep);
  const d = descriptor(p, fd), o = N(op), key = N(fd);
  if (d === ep) fail(E.INVAL);
  if (d.kind === 'file' || d.kind === 'dir') fail(E.PERM); // a regular file is always ready: Linux will not watch it
  const read = () => ({events: p.view.getUint32(N(event), true) | 0, data: p.view.getBigUint64(N(event) + 4, true)});
  if (o === 1) { // ADD
    if (interest.has(key)) fail(E.EXIST);
    interest.set(key, {desc: d, ...read(), seen: -1, off: false});
  } else if (o === 2) { // DEL
    if (!interest.delete(key)) fail(E.NOENT);
  } else if (o === 3) { // MOD
    const e = interest.get(key) ?? fail(E.NOENT);
    Object.assign(e, read(), {seen: -1, off: false});
  } else fail(E.INVAL);
  return 0;
}

function epollWait(p: Proc, epfd: bigint, events: bigint, max: bigint, timeout: number, mask = 0): number {
  const ep = descriptor(p, epfd);
  if (ep.kind !== 'epoll' || N(max) <= 0) fail(E.INVAL);
  swapMask(p, mask);
  const ready = epollReady(p, ep, N(max));
  if (ready.length || timeout === 0 || timedOut(p, timeout < 0 ? null : timeout)) {
    ready.forEach(({events: r, data, entry}, k) => {
      p.view.setUint32(N(events) + k * 12, r >>> 0, true);
      p.view.setBigUint64(N(events) + k * 12 + 4, data, true);
      entry.seen = changes(p, entry.desc);
      if (entry.events & EPOLL.ONESHOT) entry.off = true;
    });
    restoreMask(p);
    return ready.length;
  }
  throw new Wait();
}

function epollCreate(p: Proc, flags: number): number {
  const d = new Description('epoll', {flags: 0});
  d.interest = new Map();
  const fd = p.fds.install(d, {cloexec: !!(flags & O.CLOEXEC)});
  if (fd < 0) fail(E.MFILE);
  return fd;
}

function eventfd(p: Proc, initval: number, flags: number): number {
  if (flags & ~(1 | O.NONBLOCK | O.CLOEXEC)) fail(E.INVAL);
  const d = new Description('eventfd', {flags: O.RDWR | (flags & O.NONBLOCK)});
  d.event = {count: BigInt.asUintN(32, BigInt(initval)), semaphore: !!(flags & 1), changes: 0};
  const fd = p.fds.install(d, {cloexec: !!(flags & O.CLOEXEC)});
  if (fd < 0) fail(E.MFILE);
  return fd;
}

function readTimer(p: Proc, d: Description, length: number, parts: [number, number][]): number {
  // Reject addresses outside the Linux user range before waiting or
  // consuming ticks. A copy to unmapped memory inside that range is later.
  for (const [base, len] of parts) {
    if (len < 0 || base < 0 || base + len > TASK_SIZE) fail(E.FAULT);
  }
  if (length < 8) fail(E.INVAL);
  const ticks = (d.timer ?? fail(E.INVAL)).read();
  if (!ticks) { if (d.flags & O.NONBLOCK) fail(E.AGAIN); throw new Wait(); }
  const bytes = new Uint8Array(8), into = p.bytes;
  new DataView(bytes.buffer).setBigUint64(0, ticks, true);
  let copied = 0;
  for (const [base, len] of parts) {
    const wanted = Math.min(len, 8 - copied);
    if (!wanted) continue;
    // As Linux's read_iter: return the short copy if it reached any bytes.
    const available = base < 4096 ? 0 : Math.max(0, Math.min(wanted, into.length - base));
    if (available) into.set(bytes.subarray(copied, copied + available), base);
    copied += available;
    if (available < wanted) return copied || fail(E.FAULT);
    if (copied === 8) break;
  }
  return copied;
}

// The x86-64 timerfd ABI uses two signed 64-bit timespecs, interval first.
const BILLION = 1_000_000_000n;
function timerSpec(p: Proc, at: number): bigint {
  const seconds = p.view.getBigInt64(at, true), nanos = p.view.getBigInt64(at + 8, true);
  if (seconds < 0n || nanos < 0n || nanos >= BILLION) fail(E.INVAL);
  return capTimerTime(seconds * BILLION + nanos);
}
function putTimer(p: Proc, at: number, [interval, remaining]: [bigint, bigint]): void {
  if (at < 4096) fail(E.FAULT);
  whole(p, at, 32);
  const put = (offset: number, ns: bigint) => {
    p.view.setBigInt64(offset, ns / BILLION, true);
    p.view.setBigInt64(offset + 8, ns % BILLION, true);
  };
  put(at, interval);
  put(at + 16, remaining);
}
const {monotonic} = clocks();

function timerfd(p: Proc, clock: number, flags: number): number {
  if (clock !== 1 || (flags & ~(O.CLOEXEC | O.NONBLOCK))) fail(E.INVAL);
  const d = new Description('timerfd', {flags: O.RDWR | (flags & O.NONBLOCK)});
  const k = p.kernel;
  const timer = d.timer = new TimerFd({
    now: monotonic,
    schedule(deadline, fire) {
      // The guest clock shares the queue's origin but can round differently.
      // Wait at least a microsecond before rechecking, and stay within setTimeout's limit.
      const host = steady();
      const at = Math.min(host + 0x7fffffff, Math.max(Number(deadline) / 1e6, host + 0.001));
      // A retry may already hold this wake in its snapshot of the queue.
      let cancelled = false;
      const wake = k.addTimer(at, () => { if (!cancelled) fire(); });
      return () => { cancelled = true; k.removeTimer(wake); };
    },
    notifyReady() { k.dirty = true; },
  });
  d.gone = () => timer.close();
  const fd = p.fds.install(d, {cloexec: !!(flags & O.CLOEXEC)});
  return fd < 0 ? fail(E.MFILE) : fd;
}

/** A timespec at `at` as milliseconds (null: none given, so no timeout). */
const timespecMs = (p: Proc, at: number): number | null => at ? Number(readTimespec(p, at)) / 1e6 : null;
/** A timeval at `at` as milliseconds. */
const timevalMs = (p: Proc, at: number): number | null => (at ? Number(p.view.getBigInt64(at, true)) * 1000 + Number(p.view.getBigInt64(at + 8, true)) / 1e3 : null);

/**
 * The console as a terminal, where it says it is one: set as Linux sets one (`stty sane`): a line at a time, echoed,
 * signals from keys. What is typed comes in lines, edited and shown by the page; ECHO says whether it shows them (off:
 * a password, out of sight).
 */
const TERMIOS = {iflag: 0x500, oflag: 0x5, cflag: 0xbf, lflag: 0x8a3b};
const ICANON = 2, ECHO = 8, ECHOK = 0x20;

/**
 * How the Prompt's shell (the session's first process) has the terminal set, as it reads it: the page edits its lines,
 * so it never sees ECHO while a line is read a line at a time; else its line editor (BusyBox's) would take the line
 * from the page, read key by key and echo it itself (once `stty echo` or `reset` had put ECHO there). ECHO is what the
 * rest last set it to (`echo`), the shell only hushing it, as `read -s` does: ECHOK put out with it.
 */
const shells = (k: Kern, p: Proc): boolean => p.pid === k.tty.sid;
const seenBy = (k: Kern, p: Proc, lflag: number): number => (shells(k, p) && lflag & ICANON ? lflag & ~ECHO : lflag);
function setBy(k: Kern, p: Proc, tio: Termios, lflag: number): number {
  if (!shells(k, p)) { tio.echo = lflag & ECHO; return lflag; }
  return (lflag & ~ECHO) | (lflag & ECHOK ? tio.echo : 0);
}

/**
 * The terminal handed between the shell and its jobs (TIOCSPGRP), as bash hands it (BusyBox's ash does not): how the
 * shell had it set is kept as it hands it to a job; taken back from a job a signal cut short (killed, or stopped: then
 * kept for when it is brought back, fg) that left it reading key by key, put back as the shell had it, so its prompt
 * line is a line again. A job that ended of itself leaves it as it set it (`stty raw`), as there.
 */
const setting = (tio: Termios): Termios => ({iflag: tio.iflag, oflag: tio.oflag, cflag: tio.cflag, lflag: tio.lflag, echo: tio.echo, cc: tio.cc.slice()});
function handed(k: Kern, tio: Termios, g: number): void {
  const shell = k.tty.sid, from = k.tty.fg;
  if (g === from) return;
  const put = (to: Termios): void => {
    const was = tio.lflag, wasOut = tio.oflag;
    Object.assign(tio, setting(to));
    if (tio.lflag !== was || tio.oflag !== wasOut) k.console.mode?.({iflag: tio.iflag, oflag: tio.oflag, lflag: tio.lflag});
  };
  if (g === shell) {
    const cut = k.tty.cut === from && !(tio.lflag & ICANON);
    k.tty.left = cut ? {pgid: from, setting: setting(tio)} : null;
    k.tty.cut = 0;
    if (cut && k.tty.shell) put(k.tty.shell);
    return;
  }
  if (from === shell) k.tty.shell = setting(tio);
  if (k.tty.left?.pgid === g) put(k.tty.left.setting);
  k.tty.left = null;
}

function ioctl(p: Proc, d: Description, request: number, arg: number): number {
  const k = p.kernel, r = request, v = p.view;
  if (r === 0x5421) { // FIONBIO
    if (v.getInt32(arg, true)) d.flags |= O.NONBLOCK; else d.flags &= ~O.NONBLOCK;
    return 0;
  }
  if (r === 0x5451 || r === 0x5450) return 0; // FIOCLEX, FIONCLEX (the table's: done by fcntl too)
  if (r === 0x541b) { // FIONREAD
    const n = d.kind === 'pipe-r' || d.kind === 'pipe-rw' ? pipeOf(d).size : d.kind === 'socket' ? net.pending(d) : d.kind === 'console' ? k.console.pending?.() ?? 0 : d.kind === 'file' ? Math.max(0, fileOf(d).size - d.offset) : null;
    v.setInt32(arg, n ?? fail(E.NOTTY), true);
    return 0;
  }
  // A socket's (SIOCOUTQ, what an interface is): sys-net.ts's.
  if (d.kind === 'socket') return net.control(p, d, r, arg);
  // A terminal a program made (pty.ts): either end of it.
  if (d.pty) return pty.control(p, d, r, arg, (made, cloexec) => { const fd = p.fds.lowest(); if (fd < 0) { made.retain().release(); fail(E.MFILE); } return p.fds.install(made, {fd, cloexec}); }) ?? fail(E.NOTTY);
  // The console's output, where what is written to it is shown as a terminal's screen (`screen`: the app's Prompt), is
  // a terminal to what writes to it: as wide as the screen, set as a terminal is, so a listing comes in columns. What
  // reads keys from it is not, until the console is interactive (the keys are sent a line at a time).
  if (d.kind === 'console' && !k.console.interactive && k.console.screen && (d.path === 'stdout' || d.path === 'stderr')) {
    if (r === 0x5413) { // TIOCGWINSZ
      p.bytes.fill(0, arg, arg + 8);
      v.setUint16(arg, k.console.rows ?? 24, true);
      v.setUint16(arg + 2, k.console.cols ?? 80, true);
      return 0;
    }
    if (r === 0x5401) { // TCGETS
      p.bytes.fill(0, arg, arg + 36);
      v.setUint32(arg, TERMIOS.iflag, true); v.setUint32(arg + 4, TERMIOS.oflag, true);
      v.setUint32(arg + 8, TERMIOS.cflag, true); v.setUint32(arg + 12, TERMIOS.lflag, true);
      return 0;
    }
    return -E.NOTTY;
  }
  // The rest are a terminal's, and only the console is one (when it says it is interactive). Not one: what every
  // program's stdio asks of its output once (isatty), so given back.
  if (d.kind !== 'console' || !k.console.interactive) return -E.NOTTY;
  k.tty.termios ??= {...TERMIOS, echo: TERMIOS.lflag & ECHO, cc: new Uint8Array([3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0, 0, 0])};
  const tio = k.tty.termios;
  switch (r) {
    case 0x5401: // TCGETS
      p.bytes.fill(0, arg, arg + 36);
      v.setUint32(arg, tio.iflag, true); v.setUint32(arg + 4, tio.oflag, true);
      v.setUint32(arg + 8, tio.cflag, true); v.setUint32(arg + 12, seenBy(k, p, tio.lflag), true);
      p.bytes.set(tio.cc, arg + 17);
      return 0;
    case 0x5402: case 0x5403: case 0x5404: { // TCSETS, TCSETSW, TCSETSF
      const was = tio.lflag, wasOut = tio.oflag;
      tio.iflag = v.getUint32(arg, true); tio.oflag = v.getUint32(arg + 4, true);
      tio.cflag = v.getUint32(arg + 8, true); tio.lflag = setBy(k, p, tio, v.getUint32(arg + 12, true));
      tio.cc = p.bytes.slice(arg + 17, arg + 36);
      // What shows the terminal hears how keys are now read (a line at a time, or each as it comes; echoed or not;
      // signals from keys or not) and how lines are put out, as it is the one that reads the keys.
      if (tio.lflag !== was || tio.oflag !== wasOut) k.console.mode?.({iflag: tio.iflag, oflag: tio.oflag, lflag: tio.lflag});
      return 0;
    }
    case 0x5413: // TIOCGWINSZ
      p.bytes.fill(0, arg, arg + 8);
      v.setUint16(arg, k.console.rows ?? 24, true);
      v.setUint16(arg + 2, k.console.cols ?? 80, true);
      return 0;
    case 0x5414: // TIOCSWINSZ
      k.console.rows = v.getUint16(arg, true);
      k.console.cols = v.getUint16(arg + 2, true);
      for (const q of k.group(k.tty.fg)) send(k, q, SIG.WINCH, {code: SI.KERNEL});
      return 0;
    case 0x540f: v.setInt32(arg, nrIn(k.numbers, p.pidns, k.tty.fg), true); return 0; // TIOCGPGRP
    case 0x5410: { // TIOCSPGRP: a group of the terminal's session
      const asked = v.getInt32(arg, true), g = byNr(p.pidns, asked);
      if (p.sid !== k.tty.sid) fail(E.NOTTY);
      if (asked < 0) fail(E.INVAL);
      if (!k.hasGroup(g, p.sid)) fail(E.PERM);
      handed(k, tio, g);
      k.tty.fg = g;
      return 0;
    }
    case 0x5429: v.setInt32(arg, nrIn(k.numbers, p.pidns, k.tty.sid), true); return 0; // TIOCGSID
    case 0x540e: // TIOCSCTTY
      if (p.sid !== p.pid) fail(E.PERM);
      k.tty.sid = p.sid;
      k.tty.fg = p.pgid;
      return 0;
    case 0x5422: return 0; // TIOCNOTTY
    case 0x540b: case 0x5409: case 0x540a: case 0x5425: return 0; // TCFLSH, TCSBRK, TCXONC, TCSBRKP
  }
  return fail(E.NOTTY);
}
/**
 * chown of what `x` is, to `uid` and `gid` as the caller's user namespace numbers them (-1: as it is; one that
 * namespace has no number for, EINVAL). Its owner is changed by one with CAP_CHOWN over it; its group by that one,
 * or by its owner to a group the owner is in. As Linux's, it takes away a file's set-user-ID bit, and its
 * set-group-ID bit where the group may run it.
 */
function chown(p: Proc, x: {mnt: Mount | null; node: Entry}, uid: bigint, gid: bigint): number {
  const c = p.cred, node = x.node, want = (id: bigint, group: boolean): number => {
    const n = Number(BigInt.asUintN(32, id));
    if (n === 0xffffffff) return -1;
    const k = idOf(c.ns, n, group);
    return k < 0 ? fail(E.INVAL) : k;
  };
  const u = want(uid, false), g = want(gid, true);
  writable(x.mnt);
  const over = capableOver(c, node, CAP.CHOWN), mine = c.fsuid === node.uid;
  if (u >= 0 && !over && !(mine && u === node.uid)) fail(E.PERM);
  if (g >= 0 && !over && !(mine && (g === c.fsgid || c.groups.includes(g)))) fail(E.PERM);
  if (u >= 0) node.uid = u;
  if (g >= 0) node.gid = g;
  if (!node.isDir) {
    node.mode &= ~0o4000;
    if (node.mode & 0o010) node.mode &= ~0o2000;
  }
  return 0;
}

/** chmod of what `x` is, by its owner (or one who stands for it); its set-group-ID bit kept only by one of that group (or CAP_FSETID). */
function chmod(p: Proc, x: {mnt: Mount | null; node: Entry}, mode: bigint): number {
  const c = p.cred, node = x.node;
  writable(x.mnt);
  if (!owns(c, node)) fail(E.PERM);
  let m = N(mode) & 0o7777;
  if (!node.isDir && m & 0o2000 && c.fsgid !== node.gid && !c.groups.includes(node.gid) && !capableOver(c, node, CAP.FSETID)) m &= ~0o2000;
  node.mode = (node.mode & ~0o7777) | m;
  return 0;
}

function dup(p: Proc, oldfd: bigint, newfd: number, cloexec: boolean): number {
  const d = descriptor(p, oldfd);
  if (newfd < 0 || newfd >= p.fds.limit) fail(E.BADF);
  return p.fds.install(d, {fd: newfd, cloexec});
}

export const FILE_CALLS: Calls = {
  0(fd, buf, len) { return readInto(this, descriptor(this, fd), N(buf), N(len)); },
  23(nfds, r, w, e, tv) { // select, which says what time was left
    const ms = timevalMs(this, N(tv)), s = this.call!.state;
    const n = select(this, nfds, [r, w, e], ms ?? -1);
    if (N(tv) && ms !== null) {
      const left = Math.max(0, (s.deadline ?? steady()) - steady());
      this.view.setBigInt64(N(tv), BigInt(Math.floor(left / 1000)), true);
      this.view.setBigInt64(N(tv) + 8, BigInt(Math.floor((left % 1000) * 1000)), true);
    }
    return n;
  },
  270(nfds, r, w, e, ts, sig) { // pselect6: sig points at {sigset *, size}
    const mask = N(sig) ? Number(this.view.getBigUint64(N(sig), true)) : 0;
    return select(this, nfds, [r, w, e], timespecMs(this, N(ts)) ?? -1, mask);
  },
  213() { return epollCreate(this, 0); },
  291(flags) { return epollCreate(this, N(flags)); },
  233(epfd, op, fd, event) { return epollCtl(this, epfd, op, fd, event); },
  232(epfd, events, max, timeout) { return epollWait(this, epfd, events, max, Number(BigInt.asIntN(32, timeout))); },
  281(epfd, events, max, timeout, mask) { return epollWait(this, epfd, events, max, Number(BigInt.asIntN(32, timeout)), N(mask)); },
  441(epfd, events, max, ts, mask) { return epollWait(this, epfd, events, max, timespecMs(this, N(ts)) ?? -1, N(mask)); },
  283(clock, flags) { return timerfd(this, Number(BigInt.asIntN(32, clock)), Number(BigInt.asIntN(32, flags))); },
  286(fd, flags, source, previous) { // timerfd_settime
    const at = N(source), mode = Number(BigInt.asIntN(32, flags));
    if (at < 4096) fail(E.FAULT);
    whole(this, at, 32);
    // CANCEL_ON_SET can be passed, but is inert with a monotonic clock.
    if (mode & ~3) fail(E.INVAL);
    const interval = timerSpec(this, at), value = timerSpec(this, at + 16);
    const old = (descriptor(this, fd).timer ?? fail(E.INVAL)).set(value, interval, !!(mode & 1));
    if (previous) putTimer(this, N(previous), old);
    return 0;
  },
  287(fd, out) { // timerfd_gettime
    putTimer(this, N(out), (descriptor(this, fd).timer ?? fail(E.INVAL)).get());
    return 0;
  },
  284(initval) { return eventfd(this, N(initval), 0); },
  290(initval, flags) { return eventfd(this, N(initval), N(flags)); },
  436(first, last, flags) { // close_range
    const from = Number(BigInt.asUintN(32, first)), to = Number(BigInt.asUintN(32, last)), cloexec = N(flags) & 4;
    if (from > to) fail(E.INVAL);
    for (const fd of [...this.fds.slots.keys()]) if (fd >= from && fd <= to) { if (cloexec) this.fds.setCloexec(fd, true); else this.fds.close(fd); }
    return 0;
  },
  1(fd, buf, len) { return writeFrom(this, descriptor(this, fd), N(buf), N(len)); },
  2(name, flags, mode) { return openAt(this, BigInt(AT_FDCWD), name, flags, mode); },
  3(fd) { if (!this.fds.close(N(fd))) fail(E.BADF); return 0; },
  4(name, st) { return statAt(this, BigInt(AT_FDCWD), path(this, name), true, st); },
  5(fd, st) { return statOpen(this, descriptor(this, fd), st); },
  6(name, st) { return statAt(this, BigInt(AT_FDCWD), path(this, name), false, st); },
  7(fds, count, timeout) { return poll(this, fds, count, Number(BigInt.asIntN(32, timeout))); },
  271(fds, count, spec, mask, maskSize) {
    if (this.memory?.mappedVm && mask && maskSize !== 8n) fail(E.INVAL);
    const timeout = this.call!.state.deadline === undefined ? timespecMs(this, N(spec)) ?? -1 : -1;
    return poll(this, fds, count, timeout, N(mask));
  },
  8(fd, offset, whence) {
    const d = descriptor(this, fd);
    if (d.timer) return N(whence) >= 0 && N(whence) <= 4 ? 0 : fail(E.INVAL);
    if (d.kind === 'pipe-r' || d.kind === 'pipe-w' || d.kind === 'pipe-rw' || d.kind === 'socket' || d.kind === 'console') fail(E.SPIPE);
    if (d.kind === 'dir') { if (N(offset) === 0 && N(whence) === 0) { d.offset = 0; d.after = undefined; return 0; } return fail(E.INVAL); }
    const start = [0, d.offset, d.node instanceof File ? d.node.size : 0][N(whence)];
    if (start === undefined || start + N(offset) < 0) fail(E.INVAL);
    d.offset = start + N(offset);
    return d.offset;
  },
  16(fd, request, arg) { return ioctl(this, descriptor(this, fd), Number(BigInt.asUintN(32, request)), N(arg)); },
  17(fd, buf, len, off) { return readInto(this, descriptor(this, fd), N(buf), N(len), N(off)); },
  18(fd, buf, len, off) { return writeFrom(this, descriptor(this, fd), N(buf), N(len), N(off)); },
  19(fd, vec, count) { return readv(this, descriptor(this, fd), vec, count); },
  20(fd, vec, count) { return writev(this, descriptor(this, fd), vec, count); },
  295(fd, vec, count, off) { return readv(this, descriptor(this, fd), vec, count, N(off)); }, // preadv
  296(fd, vec, count, off) { return writev(this, descriptor(this, fd), vec, count, N(off)); }, // pwritev
  21(name, mode) { return access(this, BigInt(AT_FDCWD), name, mode); },
  22(fds) { return pipe(this, fds, 0n); },
  // dup: the lowest descriptor free; none left, EMFILE (before: -1, which a call's value reads as EPERM).
  32(fd) { const d = descriptor(this, fd), to = this.fds.install(d); return to < 0 ? fail(E.MFILE) : to; },
  33(oldfd, newfd) { if (N(oldfd) === N(newfd)) { descriptor(this, oldfd); return N(newfd); } return dup(this, oldfd, N(newfd), false); },
  72(fd, cmd, arg) {
    const d = descriptor(this, fd), c = N(cmd);
    if (c === 0 || c === 1030) { // F_DUPFD, F_DUPFD_CLOEXEC
      // From past the descriptor limit: EINVAL; none free below it: EMFILE.
      if (N(arg) < 0 || N(arg) >= this.fds.limit) fail(E.INVAL);
      const target = this.fds.lowest(N(arg));
      if (target < 0) fail(E.MFILE);
      return this.fds.install(d, {fd: target, cloexec: c === 1030});
    }
    if (c === 1) return this.fds.cloexec(N(fd)) ? 1 : 0;
    if (c === 2) { this.fds.setCloexec(N(fd), (N(arg) & 1) === 1); return 0; }
    if (c === 3) return d.flags;
    if (c === 4) { d.flags = (d.flags & ~(O.APPEND | O.NONBLOCK)) | (N(arg) & (O.APPEND | O.NONBLOCK)); return 0; }
    if (c === 1032) return pipeOf(d).capacity; // F_GETPIPE_SZ
    if (c === 1031) { // F_SETPIPE_SZ
      const n = pipeOf(d).resize(N(arg));
      if (n === -1) fail(E.PERM);
      if (n === -2) fail(E.BUSY);
      return n;
    }
    if (c === 1033 || c === 1034) { // F_ADD_SEALS, F_GET_SEALS
      if (d.flags & O_PATH) fail(E.BADF);
      if (c === 1033 && (d.flags & 3) === 0) fail(E.PERM);
      const node = d.node instanceof Memfd ? d.node : fail(E.INVAL);
      if (c === 1034) return node.seals;
      node.addSeals(Number(BigInt.asUintN(32, arg)));
      return 0;
    }
    if (c === 5 || c === 6 || c === 7 || c === 36 || c === 37 || c === 38) return recordLock(this, d, c, N(arg));
    return 0; // the rest succeed trivially
  },

  // flock: LOCK_SH 1 or LOCK_EX 2, or LOCK_UN 8; with LOCK_NB 4 it says EWOULDBLOCK rather than wait. Waiting, it is
  // made again when another call is done (a lock let go is one: LOCK_UN, the last close, an exit).
  73(fd, op) {
    const d = descriptor(this, fd), o = N(op), kind = o & ~4;
    if (kind === 8) { unflock(d); return 0; }
    if (kind !== 1 && kind !== 2) fail(E.INVAL);
    if (flock(d, kind === 2)) return 0;
    if (o & 4) fail(E.AGAIN);
    throw new Wait();
  },
  74() { return 0; }, 75() { return 0; },
  // What is written is where it goes already (memory; a repo's files mirrored as they change): nothing to wait for.
  162() { return 0; }, // sync
  306(fd) { descriptor(this, fd); return 0; }, // syncfs
  277(fd) { descriptor(this, fd); return 0; }, // sync_file_range
  221(fd) { // fadvise64: advice, taken and not needed (every file is in memory once read)
    const d = descriptor(this, fd);
    if (d.kind !== 'file' && d.kind !== 'dir' && d.kind !== 'device') fail(E.SPIPE);
    return 0;
  },
  // Extended attributes (setfattr, setcap, setfacl): by path (following a link, or not: l*) or by descriptor.
  188(name, at, value, size, flags) { return setXattr(this, xnode(this, name, true), at, value, size, flags); }, // setxattr
  189(name, at, value, size, flags) { return setXattr(this, xnode(this, name, false), at, value, size, flags); }, // lsetxattr
  190(fd, at, value, size, flags) { return setXattr(this, xnodeOf(this, fd), at, value, size, flags); }, // fsetxattr
  191(name, at, value, size) { return getXattr(this, xnode(this, name, true), at, value, size); }, // getxattr
  192(name, at, value, size) { return getXattr(this, xnode(this, name, false), at, value, size); }, // lgetxattr
  193(fd, at, value, size) { return getXattr(this, xnodeOf(this, fd), at, value, size); }, // fgetxattr
  194(name, list, size) { return listXattr(this, xnode(this, name, true), list, size); }, // listxattr
  195(name, list, size) { return listXattr(this, xnode(this, name, false), list, size); }, // llistxattr
  196(fd, list, size) { return listXattr(this, xnodeOf(this, fd), list, size); }, // flistxattr
  197(name, at) { return removeXattr(this, xnode(this, name, true), at); }, // removexattr
  198(name, at) { return removeXattr(this, xnode(this, name, false), at); }, // lremovexattr
  199(fd, at) { return removeXattr(this, xnodeOf(this, fd), at); }, // fremovexattr
  319(name, flags) { // memfd_create: a file in no directory, as shared anonymous memory is
    const f = Number(BigInt.asUintN(32, flags));
    if (f & ~0x7) fail(E.INVAL); // MFD_CLOEXEC, MFD_ALLOW_SEALING, MFD_HUGETLB
    const node = new Memfd(!!(f & 2));
    node.uid = this.cred.fsuid;
    node.gid = this.cred.fsgid;
    node.nlink = 0;
    const d = new Description('file', {node, flags: O.RDWR, path: `/memfd:${this.cstring(N(name))} (deleted)`});
    const fd = this.fds.install(d, {cloexec: !!(f & 1)});
    if (fd < 0) fail(E.MFILE);
    return fd;
  },
  285(fd, mode, offset, len) { // fallocate: room made (a file's bytes are memory: zeros), or a range made zero
    const d = descriptor(this, fd), m = N(mode), at = N(offset), n = N(len);
    // As Linux asks: open for writing, then a file.
    if ((d.flags & 3) === 0) fail(E.BADF);
    if (d.kind !== 'file') fail(d.kind.startsWith('pipe') || d.kind === 'socket' ? E.SPIPE : E.NODEV);
    if (at < 0 || n <= 0) fail(E.INVAL);
    const KEEP_SIZE = 1, PUNCH_HOLE = 2, ZERO_RANGE = 0x10, node = fileOf(d);
    if (m & ~(KEEP_SIZE | PUNCH_HOLE | ZERO_RANGE)) fail(E.OPNOTSUPP);
    if ((m & PUNCH_HOLE) && !(m & KEEP_SIZE)) fail(E.INVAL);
    if (node instanceof Memfd && !(m & PUNCH_HOLE)) node.checkGrowth(at + n);
    // Preserve the existing truncate refusal before a lazy callback can run.
    if (m === 0 && at + n > node.size) {
      if (!Number.isInteger(at + n)) fail(E.INVAL);
      if (at + n > FILE_MOST) fail(E.FBIG);
    }
    materializeFor(this, node);
    if (m & (PUNCH_HOLE | ZERO_RANGE)) {
      const end = m & KEEP_SIZE ? Math.min(at + n, node.size) : at + n;
      if (end > at) node.write(at, new Uint8Array(end - at));
      return 0;
    }
    if (!(m & KEEP_SIZE) && at + n > node.size) node.truncate(at + n);
    return 0;
  },
  40(out, from, offsetAt, count) { // sendfile: a file's bytes written to `out`, as a write of them is (it may wait)
    const dout = descriptor(this, out), din = descriptor(this, from);
    if (din.kind !== 'file' || (din.flags & 3) === O.WRONLY) fail(E.INVAL);
    if ((dout.flags & 3) === 0 && dout.kind === 'file') fail(E.BADF);
    const at = N(offsetAt) ? Number(this.view.getBigInt64(N(offsetAt), true)) : din.offset;
    if (at < 0) fail(E.INVAL);
    const data = fileOf(din).read(at, at + Math.min(N(count), 1 << 20));
    if (!data.length) return 0;
    const n = writeData(this, dout, data);
    if (N(offsetAt)) this.view.setBigInt64(N(offsetAt), BigInt(at + n), true); else din.offset = at + n;
    return n;
  },
  326(inFd, inAt, outFd, outAt, len, flags) { // copy_file_range: between files, done here
    if (N(flags)) fail(E.INVAL);
    const din = descriptor(this, inFd), dout = descriptor(this, outFd);
    if (din.kind !== 'file' || dout.kind !== 'file') fail(E.INVAL);
    if ((din.flags & 3) === O.WRONLY || (dout.flags & 3) === 0 || (dout.flags & O.APPEND)) fail(E.BADF);
    const from = N(inAt) ? Number(this.view.getBigInt64(N(inAt), true)) : din.offset;
    const to = N(outAt) ? Number(this.view.getBigInt64(N(outAt), true)) : dout.offset;
    if (from < 0 || to < 0) fail(E.INVAL);
    const identity = this.readIdentity(), inputRevision = din.offsetRevision, outputRevision = dout.offsetRevision;
    const ready = () => {
      identity();
      if (din.offsetRevision !== inputRevision || dout.offsetRevision !== outputRevision) throw new ReadLifetimeError();
    };
    let data: Uint8Array;
    // Retain owned source bytes across destination loading; no guest or offset effects yet.
    try { data = fileOf(din).snapshotRange(from, from + Math.min(N(len), 1 << 30)); }
    finally { ready(); }
    if (din.node === dout.node && from < to + data.length && to < from + data.length) fail(E.INVAL);
    let written = 0;
    if (data.length) {
      const target = fileOf(dout);
      try { target.materialize(); }
      finally { ready(); }
      written = target.write(to, data);
    }
    if (N(inAt)) this.view.setBigInt64(N(inAt), BigInt(from + written), true); else din.offset = from + written;
    if (N(outAt)) this.view.setBigInt64(N(outAt), BigInt(to + written), true); else dout.offset = to + written;
    return written;
  },
  // preadv2 and pwritev2: preadv and pwritev, an offset of -1 the descriptor's own (RWF_ flags change nothing here).
  327(fd, vec, count, pos) { const at = N(pos); return readv(this, descriptor(this, fd), vec, count, at === -1 ? null : at); },
  328(fd, vec, count, pos) { const at = N(pos); return writev(this, descriptor(this, fd), vec, count, at === -1 ? null : at); },
  // truncate and ftruncate, each refusal in Linux's order (do_sys_truncate, do_sys_ftruncate): a negative length is
  // EINVAL before the name or the descriptor is looked at; then what the name or the descriptor is (a folder by its
  // name EISDIR; anything else not a file, and a descriptor not open for writing, EINVAL); then the length a file
  // holds here (EFBIG). Refused, the file is as it was. (Before: any length was taken, by any descriptor.)
  76(name, length) {
    const n = N(length);
    if (n < 0) fail(E.INVAL);
    const x = at(this, BigInt(AT_FDCWD), path(this, name)), node = x.node;
    if (node.isDir) fail(E.ISDIR);
    if (!(node instanceof File)) return fail(E.INVAL);
    if (x.mnt.sb.readonly) fail(E.ROFS);
    if (!may(this.cred, node, MAY.WRITE)) fail(E.ACCES);
    writable(x.mnt);
    truncateFor(this, node, n);
    return 0;
  },
  77(fd, length) {
    const n = N(length);
    if (n < 0) fail(E.INVAL);
    const d = descriptor(this, fd);
    if (d.kind !== 'file' || !(d.flags & 3)) fail(E.INVAL);
    truncateFor(this, fileOf(d), n);
    return 0;
  },
  79(buf, size) {
    // (Removed since it was gone to, it lies nowhere: ENOENT, as Linux says. Out of its root's reach, it is said to be.)
    const here = this.fs.pwd;
    if (here.node instanceof Dir && here.node.lies === false) fail(E.NOENT);
    const bytes = enc.encode(pathOf(this.fs.root, here.mnt, here.node, null, '', '(unreachable)') + '\0');
    if (bytes.length > N(size)) fail(E.RANGE);
    this.bytes.set(bytes, N(buf));
    return bytes.length;
  },
  80(name) {
    const x = at(this, BigInt(AT_FDCWD), path(this, name));
    if (!(x.node instanceof Dir)) return fail(E.NOTDIR);
    if (!may(this.cred, x.node, MAY.EXEC)) fail(E.ACCES);
    this.fs.go({mnt: x.mnt, node: x.node});
    return 0;
  },
  81(fd) {
    const d = descriptor(this, fd);
    if (!(d.node instanceof Dir) || !d.mnt) return fail(E.NOTDIR);
    if (!may(this.cred, d.node, MAY.EXEC)) fail(E.ACCES);
    this.fs.go({mnt: d.mnt, node: d.node});
    return 0;
  },
  82(a, b) { return rename(this, BigInt(AT_FDCWD), a, BigInt(AT_FDCWD), b); },
  83(name, mode) { return makeDir(this, BigInt(AT_FDCWD), name, mode); },
  84(name) { return remove(this, BigInt(AT_FDCWD), name, true); },
  85(name, mode) { return openAt(this, BigInt(AT_FDCWD), name, BigInt(O.CREAT | O.WRONLY | O.TRUNC), mode); },
  86(a, b) { return FILE_CALLS[265].call(this, BigInt(AT_FDCWD), a, BigInt(AT_FDCWD), b, 0n); },
  87(name) { return remove(this, BigInt(AT_FDCWD), name, false); },
  88(target, name) { return FILE_CALLS[266].call(this, target, BigInt(AT_FDCWD), name); },
  89(name, buf, size) { return readlink(this, BigInt(AT_FDCWD), name, buf, size); },
  90(name, mode) { return chmod(this, at(this, BigInt(AT_FDCWD), path(this, name)), mode); },
  91(fd, mode) { const d = descriptor(this, fd); return d.node ? chmod(this, {mnt: d.mnt, node: d.node}, mode) : 0; },
  92(name, uid, gid) { return chown(this, at(this, BigInt(AT_FDCWD), path(this, name)), uid, gid); },
  93(fd, uid, gid) { const d = descriptor(this, fd); return d.node ? chown(this, {mnt: d.mnt, node: d.node}, uid, gid) : 0; }, // fchown
  94(name, uid, gid) { return chown(this, at(this, BigInt(AT_FDCWD), path(this, name), false), uid, gid); }, // lchown
  95(mask) { const old = this.umask; this.umask = N(mask) & 0o777; return old; },
  // utime, utimes, futimesat, utimensat: the times of a file that is there (ENOENT for one that is not, which
  // is how touch knows to make it).
  133(name, mode, dev) { return makeNode(this, BigInt(AT_FDCWD), name, mode, dev); },
  259(dirfd, name, mode, dev) { return makeNode(this, dirfd, name, mode, dev); },
  132(name, buf) {
    if (!this.bytes[N(name)]) fail(E.NOENT);
    const n = timed(this, BigInt(AT_FDCWD), name, true, !N(buf));
    if (!N(buf)) return setTimes(n, 'now', 'now');
    const t = (off: number): [number, number] => [Number(this.view.getBigInt64(N(buf) + off, true)), 0];
    return setTimes(n, t(0), t(8));
  },
  235(name, tv) { if (!this.bytes[N(name)]) fail(E.NOENT); const [a, m] = timevals(this, tv) as [Time, Time]; return setTimes(timed(this, BigInt(AT_FDCWD), name, true, bothNow(a, m)), a, m); },
  261(dirfd, name, tv) { const [a, m] = timevals(this, tv) as [Time, Time]; return setTimes(timed(this, dirfd, name, true, bothNow(a, m)), a, m); },
  280(dirfd, name, ts, flags) {
    const [a, m] = timespecs(this, ts) as [Time, Time];
    return setTimes(timed(this, dirfd, name, !(N(flags) & AT.SYMLINK_NOFOLLOW), bothNow(a, m)), a, m);
  },
  137(name, buf) { return writeStatfs(this, N(buf), at(this, BigInt(AT_FDCWD), path(this, name)).mnt); }, // statfs: the file system the path is on (it must be there)
  138(fd, buf) { return writeStatfs(this, N(buf), descriptor(this, fd).mnt); }, // fstatfs
  217(fd, buf, count) { return getdents(this, fd, buf, count); },
  257(dirfd, name, flags, mode) { return openAt(this, dirfd, name, flags, mode); },
  437(dirfd, name, how, size) { return openat2(this, dirfd, name, N(how), N(size)); },
  258(dirfd, name, mode) { return makeDir(this, dirfd, name, mode); },
  260(dirfd, name, uid, gid, flags) { // fchownat
    const f = N(flags);
    return chown(this, named(this, dirfd, name, !(f & AT.SYMLINK_NOFOLLOW), (f & AT.EMPTY_PATH) !== 0), uid, gid);
  },
  262(dirfd, name, st, flags) {
    if ((N(flags) & AT.EMPTY_PATH) && !this.bytes[N(name)]) {
      if (Number(BigInt.asIntN(32, dirfd)) === AT_FDCWD) return writeStat(this, st, this.fs.pwd.node, this.fs.pwd.mnt);
      return statOpen(this, descriptor(this, dirfd), st);
    }
    return statAt(this, dirfd, path(this, name), !(N(flags) & AT.SYMLINK_NOFOLLOW), st);
  },
  263(dirfd, name, flags) { return remove(this, dirfd, name, (N(flags) & AT.REMOVEDIR) !== 0); },
  264(od, oa, nd, na) { return rename(this, od, oa, nd, na); },
  265(od, oa, nd, na, flags) { // linkat: another name for a file, in the mount it is in (AT_SYMLINK_FOLLOW 0x400: of what a link leads to)
    const from = at(this, od, path(this, oa), (N(flags) & 0x400) !== 0), node = from.node;
    if (node.isDir) fail(E.PERM);
    const to = look(this, nd, path(this, na), 0);
    if (typeof to === 'number') return fail(to);
    if (to.node) fail(E.EXIST);
    if (from.mnt !== to.up) fail(E.XDEV);
    making(this, to).entries.set(to.name, node);
    node.nlink++;
    return 0;
  },
  266(target, dirfd, name) {
    const to = look(this, dirfd, path(this, name), 0);
    if (typeof to === 'number') return fail(to);
    const dir = making(this, to);
    dir.entries.set(to.name, owned(this, dir, new Link(this.cstring(N(target)))));
    return 0;
  },
  267(dirfd, name, buf, size) { return readlink(this, dirfd, name, buf, size); },
  268(dirfd, name, mode) { return chmod(this, at(this, dirfd, path(this, name)), mode); },
  269(dirfd, name, mode) { return access(this, dirfd, name, mode); },
  292(oldfd, newfd, flags) { if (N(oldfd) === N(newfd)) fail(E.INVAL); return dup(this, oldfd, N(newfd), (N(flags) & O.CLOEXEC) !== 0); },
  293(fds, flags) { return pipe(this, fds, flags); },
  316(od, oa, nd, na, flags) { return rename(this, od, oa, nd, na, flags); },
  332() { return fail(E.NOSYS); },
  439(dirfd, name, mode, flags) { return access(this, dirfd, name, mode, flags); },
};

function mappedUser(p: Proc) {
  const vm = p.memory?.mappedVm;
  if (!vm) throw new Error('No mapped memory owner');
  return vm.userMemory(p);
}

/** A mapped regular-file transfer uses a bounded, independent buffer. */
function regularMappedFile(d: Description): File {
  const file = d.kind === 'file' && d.node instanceof File && d.node.isFile ? d.node : fail(E.OPNOTSUPP);
  if ((file.maps?.size && !(file instanceof Memfd)) || madeOf(file)) fail(E.OPNOTSUPP);
  return file;
}

function mappedOffset(offset: bigint | null, fallback: number): number {
  const at = offset === null ? fallback : N(offset);
  return Number.isSafeInteger(at) && at >= 0 ? at : fail(E.INVAL);
}

function mapCopyCount(count: bigint): number {
  const n = BigInt.asIntN(64, count);
  if (n < 0n) fail(E.FAULT);
  return Number(n > BigInt(MAPPED_COPY_LIMIT) ? BigInt(MAPPED_COPY_LIMIT) : n);
}

function currentMappedFile(p: Proc, fd: bigint, d: Description, file: File, check: () => void): () => void {
  const revision = d.offsetRevision, {flags, mnt} = d, table = p.fds;
  return () => {
    check();
    if (p.fds !== table || table.get(N(fd)) !== d || d.closed || d.node !== file || d.offsetRevision !== revision ||
        d.flags !== flags || d.mnt !== mnt || (file.maps?.size && !(file instanceof Memfd))) throw new ReadLifetimeError();
  };
}

function mappedRead(p: Proc, fd: bigint, address: bigint, count: bigint, offset: bigint | null = null): number {
  const d = descriptor(p, fd), access = d.flags & 3;
  if (d.flags & O_PATH || access === O.WRONLY || access === 3) fail(E.BADF);
  if (d.kind === 'eventfd') {
    if (offset !== null) fail(E.SPIPE);
    const asked = mapCopyCount(count);
    return asked ? readEvent(d, asked, bytes => mappedUser(p).copyOut(N(address), bytes)) : 0;
  }
  if (d.kind === 'pipe-r' || d.kind === 'pipe-rw') {
    if (offset !== null) fail(E.SPIPE);
    const asked = mapCopyCount(count);
    if (!asked) return 0;
    const pipe = readablePipe(d);
    if (!pipe) return 0;
    const user = mappedUser(p), at = N(address), length = user.prefix(at, Math.min(asked, pipe.size), 'write');
    if (!length) fail(E.FAULT);
    const bytes = pipe.read(length);
    user.copyOut(at, bytes);
    return bytes.length;
  }
  const file = regularMappedFile(d), asked = mapCopyCount(count);
  if (!asked) return 0;
  const user = mappedUser(p), at = N(address), length = user.prefix(at, asked, 'write');
  if (!length) fail(E.FAULT);
  const source = mappedOffset(offset, d.offset), ready = currentMappedFile(p, fd, d, file, user.check);
  const bytes = new Uint8Array(length), got = file.readInto(source, bytes, 0, length, ready);
  // No offset or guest bytes are published until the source callback has
  // returned under the same descriptor and memory/mapping lifetime.
  ready();
  user.copyOut(at, bytes.subarray(0, got));
  if (offset === null) d.offset = source + got;
  return got;
}

function mappedWriteDescriptor(p: Proc, fd: bigint): Description {
  const d = descriptor(p, fd), access = d.flags & 3;
  if (d.flags & O_PATH || !access || access === 3) fail(E.BADF);
  return d;
}

function writeMappedConsole(p: Proc, fd: bigint, d: Description, bytes: Uint8Array, checkMemory: () => void): number {
  const table = p.fds, flags = d.flags;
  const check = (): void => {
    checkMemory();
    if (p.fds !== table || table.get(N(fd)) !== d || d.closed || d.flags !== flags) throw new ReadLifetimeError();
  };
  const full = p.kernel.console.full?.();
  check();
  if (full) { if (d.flags & O.NONBLOCK) fail(E.AGAIN); throw new Wait(); }
  p.kernel.say(d.path === 'stderr' ? 2 : 1, bytes);
  check(); // A delivered write is not rolled back on an embedding failure.
  return bytes.length;
}

function mappedWrite(p: Proc, fd: bigint, address: bigint, count: bigint, offset: bigint | null = null): number {
  const d = mappedWriteDescriptor(p, fd);
  if (d.kind === 'eventfd') {
    if (offset !== null) fail(E.SPIPE);
    const asked = mapCopyCount(count);
    if (!asked) return 0;
    if (asked < 8) fail(E.INVAL);
    const bytes = mappedUser(p).copyIn(N(address), 8);
    return writeEvent(d, new DataView(bytes.buffer).getBigUint64(0, true));
  }
  const terminal = d.kind === 'console', pipe = d.kind === 'pipe-w' || d.kind === 'pipe-rw';
  const file = terminal || pipe ? null : regularMappedFile(d), asked = mapCopyCount(count);
  if (!file && offset !== null) fail(E.SPIPE);
  if (!asked) return 0;
  const user = mappedUser(p), at = N(address), length = user.prefix(at, asked, 'read');
  if (!length || (!file && length !== asked)) return (pipe && p.call?.state.done) || fail(E.FAULT);
  const bytes = user.copyIn(at, length);
  if (pipe) return writeData(p, d, bytes);
  if (!file) return writeMappedConsole(p, fd, d, bytes, user.check);
  const ready = currentMappedFile(p, fd, d, file, user.check);
  try { file.materialize(); } finally { ready(); }
  const dest = mappedOffset(offset, d.flags & O.APPEND ? file.size : d.offset);
  if (dest + length > FILE_MOST) fail(E.FBIG);
  const n = file.write(dest, bytes);
  ready();
  if (offset === null) d.offset = dest + n;
  return n;
}

function mappedConsoleWritev(p: Proc, fd: bigint, address: bigint, count: bigint): number {
  const d = mappedWriteDescriptor(p, fd);
  if (d.kind !== 'console') fail(E.OPNOTSUPP);
  const vectorCount = N(count);
  if (vectorCount < 0 || vectorCount > 1024) fail(E.INVAL);
  if (!vectorCount) return 0;

  const user = mappedUser(p);
  const table = new DataView(user.copyIn(N(address), vectorCount * 16).buffer);
  const parts: Uint8Array[] = [];
  let total = 0;
  for (let at = 0; at < table.byteLength; at += 16) {
    const requested = table.getBigInt64(at + 8, true);
    if (requested < 0n) fail(E.INVAL);
    const length = Math.min(Number(requested), MAPPED_COPY_LIMIT - total);
    if (!length) continue;
    parts.push(user.copyIn(Number(table.getBigUint64(at, true)), length));
    total += length;
  }
  if (!total) return 0;

  // Snapshot every vector before the console can wait or consume bytes.
  const bytes = new Uint8Array(total);
  let at = 0;
  for (const part of parts) { bytes.set(part, at); at += part.length; }
  return writeMappedConsole(p, fd, d, bytes, user.check);
}

function mappedReadlink(p: Proc, dirfd: bigint, name: bigint, buf: bigint, size: bigint): number {
  const count = Number(BigInt.asIntN(32, size)); // Linux takes an int bufsiz.
  if (count <= 0) return -E.INVAL;
  const user = mappedUser(p), value = user.cstring(N(name));
  if (!value) return -E.NOENT; // Only named links in this profile.
  const target = readlinkTarget(p, dirfd, value);
  if (typeof target === 'number') return target;
  const limit = Math.min(count, MAPPED_COPY_LIMIT);
  // Each UTF-16 unit needs at least one UTF-8 byte; keep one more unit
  // so truncating the output bytes cannot split the input surrogate pair.
  const bytes = enc.encode(target.slice(0, limit + 1)).subarray(0, limit);
  user.copyOut(N(buf), bytes);
  return bytes.length;
}

/** Opt-in, typed kernel-copy entry points; do not inherit FILE_CALLS. */
export const MAPPED_FILE_CALLS: Calls = {
  0(fd, buf, len) { return mappedRead(this, fd, buf, len); },
  1(fd, buf, len) { return mappedWrite(this, fd, buf, len); },
  2: FILE_CALLS[2],
  3: FILE_CALLS[3],
  5: FILE_CALLS[5],
  7: FILE_CALLS[7],
  8: FILE_CALLS[8],
  17(fd, buf, len, off) { return mappedRead(this, fd, buf, len, off); },
  18(fd, buf, len, off) { return mappedWrite(this, fd, buf, len, off); },
  20(fd, vec, count) { return mappedConsoleWritev(this, fd, vec, count); },
  21: FILE_CALLS[21],
  22: FILE_CALLS[22],
  72(fd, cmd, arg) {
    switch (N(cmd)) {
      case 0: case 1: case 2: case 3: case 4: case 1030: case 1033: case 1034:
        return FILE_CALLS[72].call(this, fd, cmd, arg);
      default: return fail(E.NOSYS);
    }
  },
  77: FILE_CALLS[77],
  83: FILE_CALLS[83],
  84: FILE_CALLS[84],
  87: FILE_CALLS[87],
  88: FILE_CALLS[88],
  89(name, buf, size) { return mappedReadlink(this, BigInt(AT_FDCWD), name, buf, size); },
  217: FILE_CALLS[217],
  257: FILE_CALLS[257],
  258: FILE_CALLS[258],
  262(dirfd, name, st, flags) {
    const value = this.cstring(N(name)), mode = N(flags);
    if (mode & ~(AT.EMPTY_PATH | AT.SYMLINK_NOFOLLOW | AT.NO_AUTOMOUNT)) fail(E.INVAL);
    if (!value && mode & AT.EMPTY_PATH) {
      if (Number(BigInt.asIntN(32, dirfd)) === AT_FDCWD) return writeStat(this, st, this.fs.pwd.node, this.fs.pwd.mnt);
      return statOpen(this, descriptor(this, dirfd), st);
    }
    if (!value) fail(E.NOENT);
    return statAt(this, dirfd, value, !(mode & AT.SYMLINK_NOFOLLOW), st);
  },
  263(dirfd, name, flags) {
    if (flags & ~BigInt(AT.REMOVEDIR)) fail(E.INVAL);
    return FILE_CALLS[263].call(this, dirfd, name, flags);
  },
  266: FILE_CALLS[266],
  267(dirfd, name, buf, size) { return mappedReadlink(this, dirfd, name, buf, size); },
  269: FILE_CALLS[269],
  271: FILE_CALLS[271],
  290: FILE_CALLS[290],
  293: FILE_CALLS[293],
  319: FILE_CALLS[319],
  439: FILE_CALLS[439],
};
