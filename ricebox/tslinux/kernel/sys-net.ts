// Sockets, as a machine with no network but its loopback has them, all of them in this kernel (nothing goes out):
//
//   local (AF_UNIX)      socketpair, a name on a path (a socket node in the files) or in the abstract namespace;
//                        stream, datagram and sequenced packets; descriptors passed (SCM_RIGHTS), credentials
//                        (SCM_CREDENTIALS, SO_PEERCRED)
//   loopback (AF_INET,   TCP and UDP between this machine's own processes: bound to 127.0.0.0/8, ::1 or any
//   AF_INET6)            address (which here is those), ports taken as Linux takes them (an ephemeral one when none
//                        is given, EADDRINUSE, SO_REUSEPORT, IPV6_V6ONLY); any other address is no one's
//                        (EADDRNOTAVAIL to bind) and not reachable (ENETUNREACH), as on a machine with only `lo`
//
//   ICMP (raw sockets)   echo over loopback, as ping sends it: each raw ICMP socket sees what comes in, and the
//                        kernel answers an echo request
//   netlink              what the kernel says of its network (net-view.ts): lo, its addresses and routes
//                        (NETLINK_ROUTE, as `ip` reads them), its sockets (NETLINK_SOCK_DIAG, as `ss` does)
//
// That is what a Prompt on the device has with its network off (its own namespace, `lo` alone), and what a browser
// can give a page: no packet leaves it. Packet sockets and the other families are not here (EAFNOSUPPORT).
//
//   outside              what lies past this machine, where it was given one (linux({outside}): a port, as the tree
//                        is one; who answers is not known here). A TCP connect or a UDP datagram of the machine's own
//                        network namespace to an address that is not the machine's is asked of it: a stream's far
//                        end is its to open, refuse, write to and read from; a datagram is its to answer. A box with
//                        a network namespace of its own has none (its loopback alone), as with the network off.
//
// A connected stream (local, or TCP) is two pipes (fd.ts), one each way: each end reads its own and writes its
// peer's. So what a pipe does, a stream does as Linux's: a full one makes the writer wait and an empty one the reader,
// the last writer gone is the end of the data and the last reader gone EPIPE (and SIGPIPE, unless MSG_NOSIGNAL).
// Datagrams and packets keep their bounds in a queue of messages (Messages), each read whole or cut (MSG_TRUNC).
//
// Read, write, readv, writev, poll, select and epoll reach a socket through sys-file.ts (read, write, ready,
// changes, below); its last descriptor closed, Description.release closes it.

import {Description, Pipe} from './fd.ts';
import {E, FsError, MNT, SocketName, S_IFSOCK, walk} from './fs.ts';
import {CAP, MAY, capable, may, shownIn} from './cred.ts';
import {nrIn, type Net} from './space.ts';
import {answer, interfaceControl, traffic, type Address} from './net-view.ts';
import {Wait, utf8} from './flow.ts';
import {MAPPED_COPY_LIMIT, type MappedUserMemory} from './mapped-vm.ts';
import type {Calls, Far, Kern, Outside, Proc} from './parts.ts';
import {SIG, SI, send} from './signal.ts';
import {epoch} from '../../sods/runtime/host.ts';

declare module './fd.ts' {
  interface Description {
    /** A socket's: its end (sys-net.ts). */
    sock?: Endpoint;
  }
}
declare module './fs.ts' {
  interface SocketName {
    /** The socket bound to its path, while it is open. */
    endpoint: Endpoint | null;
  }
}
declare module './space.ts' {
  interface Net {
    /** What is a network namespace's own: the abstract names and netlink ports taken (each protocol's its own), the loopback ports. */
    abstractSockets?: Map<string, Endpoint>;
    netlinkPorts?: Map<number, Map<number, Endpoint>>;
    inetPorts?: Record<number, Map<number, Set<Endpoint>>>;
    inetNext?: number;
  }
}
declare module './parts.ts' {
  interface Kern {
    /** Every socket (net-view.ts lists those of the network namespace of the one who reads). */
    sockets?: Set<Endpoint>;
    /** A socket's descriptor was passed over a socket (SCM_RIGHTS): only then can sockets hold one another (collect). */
    socketsPassed?: boolean;
    /** collect is looking: what it lets go does not start it again. */
    collecting?: boolean;
  }
}

/** What a socket's credentials are (SO_PEERCRED, SCM_CREDENTIALS). */
interface Creds { pid: number; uid: number; gid: number }
/** A datagram or packet: its bytes, its sender's address, the descriptors and credentials it carries. */
interface Message { bytes: Uint8Array; from: Address | null; rights: Description[]; creds: Creds | null }
/** An address a call names (readAddress): a socket's of its family, a local one's name ({path} or {abstract}), or none (AF_UNSPEC). */
interface Given extends Address { path?: string; abstract?: string; unspec?: boolean }

const N = (x: bigint): number => Number(BigInt.asIntN(64, x));
const fail = (errno: number): never => { throw new FsError(errno); };
// (Those fs.ts does not name, as Linux numbers them.)
const ERR = {PROTOTYPE: 91, NOPROTOOPT: 92, PROTONOSUPPORT: 93, SOCKTNOSUPPORT: 94, ADDRINUSE: 98, ADDRNOTAVAIL: 99,
  NOTSOCK: 88, DESTADDRREQ: 89, MSGSIZE: 90, NETUNREACH: 101, ISCONN: 106, NOTCONN: 107, CONNREFUSED: 111, ALREADY: 114, INPROGRESS: 115};

const AF = {UNSPEC: 0, UNIX: 1, INET: 2, INET6: 10, NETLINK: 16};
const NETLINK = {ROUTE: 0, SOCK_DIAG: 4};
const SOCK = {STREAM: 1, DGRAM: 2, RAW: 3, SEQPACKET: 5, NONBLOCK: 0x800, CLOEXEC: 0x80000};
const IPPROTO = {IP: 0, ICMP: 1, TCP: 6, UDP: 17, IPV6: 41, ICMPV6: 58};
const MSG = {PEEK: 2, CTRUNC: 8, TRUNC: 0x20, DONTWAIT: 0x40, WAITALL: 0x100, NOSIGNAL: 0x4000, CMSG_CLOEXEC: 0x40000000};
const SOL_SOCKET = 1, SCM = {RIGHTS: 1, CREDENTIALS: 2};
const SO = {REUSEADDR: 2, TYPE: 3, ERROR: 4, SNDBUF: 7, RCVBUF: 8, REUSEPORT: 15, PASSCRED: 16, PEERCRED: 17,
  ACCEPTCONN: 30, PROTOCOL: 38, DOMAIN: 39};
const TCP_NODELAY = 1, IPV6_V6ONLY = 26;
const SOL = {IP: 0, IPV6: 41, ICMPV6: 58, RAW: 255, NETLINK: 270};
const IP_TTL = 2, IP_RECVTTL = 12, IPV6_RECVHOPLIMIT = 51, IPV6_HOPLIMIT = 52, ICMP_FILTER = 1, ICMP6_FILTER = 1;
/** The hops a packet on lo is said to have left (Linux's default TTL and hop limit). */
const HOPS = 64;
const O_NONBLOCK = 0x800;
const POLL = {IN: 1, OUT: 4, ERR: 8, HUP: 0x10, RDHUP: 0x2000};

/** What one end of a stream may have on its way to it (Linux's default socket buffer is about this), in pipe pages. */
const STREAM_ROOM = 256 << 10;
/** What a datagram or packet queue holds before a sender waits, in bytes and in messages. */
const MESSAGE_ROOM = 212992, MESSAGES = 512;
/** Descriptors one message may carry (SCM_MAX_FD). */
const RIGHTS_MOST = 253;
/** The ports given when none is asked for (Linux's ip_local_port_range). */
const EPHEMERAL = [32768, 60999];

let inodes = 1;

/** Datagrams or packets one way, each whole: what a stream's pipe is to its bytes. */
class Messages {
  readonly list: Message[] = [];
  size = 0;
  readers = 0;
  writers = 0;
  changes = 0;
  get capacity() { return MESSAGE_ROOM; }
  /** One of `n` bytes goes in now (one always does into an empty queue). */
  fits(n: number): boolean { return !this.list.length || (this.list.length < MESSAGES && this.size + n <= MESSAGE_ROOM); }
  get writable() { return this.fits(1); }
  push(m: Message): void { this.list.push(m); this.size += m.bytes.length; this.changes++; }
  shift(): Message { const m = this.list.shift()!; this.size -= m.bytes.length; this.changes++; return m; }
}

// ---- loopback addresses: 16 bytes each, an IPv4 one as IPv6 has it (::ffff:a.b.c.d) ----

const MAPPED = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff];
const mapped = (ip: Uint8Array): boolean => MAPPED.every((b, k) => ip[k] === b);
const same = (a: Uint8Array, b: Uint8Array): boolean => a.every((x, k) => x === b[k]);
const isAny = (ip: Uint8Array): boolean => ip.every((b) => b === 0) || (mapped(ip) && ip.subarray(12).every((b) => b === 0));
const isLoopback = (ip: Uint8Array): boolean => (mapped(ip) && ip[12] === 127) || (ip.subarray(0, 15).every((b) => b === 0) && ip[15] === 1);
/** A group's or everyone's address (multicast, the limited broadcast): one a socket may bind to, as on Linux. */
const isGroup = (ip: Uint8Array): boolean => (mapped(ip) ? (ip[12] >= 224 && ip[12] <= 239) || ip.subarray(12).every((b) => b === 255) : ip[0] === 0xff);
const v4 = (a: number, b: number, c: number, d: number): Uint8Array => new Uint8Array([...MAPPED, a, b, c, d]);
const ANY4 = v4(0, 0, 0, 0), ANY6 = new Uint8Array(16), LOOPBACK4 = v4(127, 0, 0, 1), LOOPBACK6 = ANY6.map((_, k) => (k === 15 ? 1 : 0));

/** One socket: its family and kind, its address, what comes to it, and the end it is connected to. */
class Endpoint {
  declare readonly kernel: Kern;
  declare readonly family: number;
  declare readonly type: number;
  declare readonly protocol: number;
  declare state: 'unconnected' | 'listening' | 'connected';
  declare readonly rx: Pipe | Messages;
  declare peer: Endpoint | null;
  declare local: Address | null;
  declare remote: Address | null;
  declare node: SocketName | null;
  declare abstract: string | null;
  declare port: {table: Map<number, Set<Endpoint>>; port: number} | null;
  declare backlog: Endpoint[];
  declare backlogMost: number;
  declare backlogAsked: number;
  declare readonly shut: {rd: boolean; wr: boolean};
  declare writes: boolean;
  declare creds: Creds;
  declare options: {passcred: boolean; reuseaddr: boolean; reuseport: boolean; v6only: boolean; nodelay: boolean; recvttl: boolean; recvhops: boolean};
  declare filter: number | Uint8Array | null;
  declare events: number;
  declare error: number;
  declare connecting: boolean;
  /** A stream that leaves the machine: its far end (the outside's), and whether it is still being made. */
  declare far: FarEnd | null;
  declare opening: boolean;
  declare closed: boolean;
  declare readonly ino: number;
  declare rights: {at: number; descs: Description[]}[];
  declare arrived: number;
  declare consumed: number;
  declare readonly net: Net;
  constructor(kernel: Kern, family: number, type: number, proc: Proc, protocol: number | null = null) {
    this.kernel = kernel;
    this.net = proc.ns.net; // the network it is in: its maker's, whoever holds it later
    this.family = family;
    this.type = type;
    // A raw or netlink socket's is the one asked for; the others', their family's and type's.
    this.protocol = protocol ?? (family === AF.UNIX ? 0 : type === SOCK.STREAM ? IPPROTO.TCP : IPPROTO.UDP);
    this.state = 'unconnected'; // | 'listening' | 'connected'
    this.rx = type === SOCK.STREAM ? new Pipe(STREAM_ROOM) : new Messages();
    this.rx.readers = 1;
    this.peer = null;
    // Its address and its peer's: a local socket's name ({bytes}: sockaddr_un's path, or null when it has none);
    // a loopback socket's {ip, port}; a netlink socket's {portid, groups}.
    this.local = null;
    this.remote = null;
    this.node = null; // the SocketName on the path it is bound to
    this.abstract = null; // its key in the abstract namespace
    this.port = null; // the port it holds in the kernel's table ({table, port})
    this.backlog = []; // connections a listener has not accepted yet: their server ends
    this.backlogMost = 0;
    this.backlogAsked = 0; // listen's, as ss says it
    this.shut = {rd: false, wr: false};
    this.writes = false; // counted among its peer's writers: from the connection (link) until it is shut for writing or closed
    this.creds = {pid: proc.pid, uid: proc.cred.euid, gid: proc.cred.egid}; // (the kernel's own numbers: said as whoever asks numbers them)
    this.options = {passcred: false, reuseaddr: false, reuseport: false, v6only: false, nodelay: false, recvttl: false, recvhops: false};
    this.filter = null; // a raw ICMP socket's types not wanted (ICMP_FILTER's mask, ICMP6_FILTER's bits)
    this.events = 0; // what else moves its readiness (a connection to accept, its peer closing)
    this.error = 0; // a connected UDP socket's pending error (its datagram refused), SO_ERROR's
    this.connecting = false; // a TCP connect that did not wait, not yet told its end
    this.far = null;
    this.opening = false;
    this.closed = false;
    this.ino = inodes++;
    // A stream's descriptors in flight (SCM_RIGHTS), each with the byte of the stream it came with.
    this.rights = [];
    this.arrived = 0; // bytes of the stream written to it so far
    this.consumed = 0; // and read
    // Every socket the kernel has, as its diagnostics list them (net-view.ts).
    (kernel.sockets ??= new Set()).add(this);
  }
  get stream(): boolean { return this.type === SOCK.STREAM; }
  get inet(): boolean { return this.family === AF.INET || this.family === AF.INET6; }
  get netlink(): boolean { return this.family === AF.NETLINK; }
  /** Whether it is connected to read or write (a stream's, a packet socket's); a datagram one is not. */
  get connectionWanted(): boolean { return this.type === SOCK.STREAM || this.type === SOCK.SEQPACKET; }
  /** Moves whenever its readiness may have (epoll's edge). */
  get changes(): number { return this.rx.changes + this.events + (this.peer ? this.peer.rx.changes : 0); }

  /** One of its descriptors was let go and others are left: perhaps only ones in flight that no one can receive (collect). */
  released(): void { if (this.kernel.socketsPassed) collect(this.kernel); }

  /** Its last descriptor closed: its peer sees the end, what it held in flight is let go, its name and port are free. */
  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (!this.shut.rd) this.rx.readers--;
    this.rx.changes++;
    const peer = this.peer;
    if (peer && peer.peer === this) {
      if (this.writes) peer.rx.writers--;
      peer.rx.changes++;
      peer.events++;
    }
    // A stream that left the machine: whoever holds its far end hears (it reads the end, and lets go).
    const far = this.far;
    if (far) { if (!peer) far.end.close(); queueMicrotask(() => far.onwrote?.()); }
    for (const r of this.rights) for (const d of r.descs) d.release();
    this.rights = [];
    if (this.rx instanceof Messages) for (const m of this.rx.list) for (const d of m.rights) d.release();
    for (const s of this.backlog) s.close();
    this.backlog = [];
    if (this.abstract !== null && this.net.abstractSockets?.get(this.abstract) === this) this.net.abstractSockets.delete(this.abstract);
    // The path stays (as on Linux: unlinked by whoever made it), and connecting to it is refused.
    if (this.node?.endpoint === this) this.node.endpoint = null;
    if (this.port) this.port.table.get(this.port.port)?.delete(this);
    const portid = this.local?.portid, ports = this.netlink ? this.net.netlinkPorts?.get(this.protocol) : undefined;
    if (portid !== undefined && ports?.get(portid) === this) ports.delete(portid);
    this.kernel.sockets?.delete(this);
  }
}

/** The descriptors in flight to `e`: those that came with a stream's bytes, and with its messages. */
const flying = (e: Endpoint): Description[] =>
  [...e.rights.flatMap((r) => r.descs), ...(e.rx instanceof Messages ? e.rx.list.flatMap((m) => m.rights) : [])];

/**
 * Sockets held only by descriptors in flight that no one can receive any more are let go, as Linux's unix_gc lets
 * them go. A socket's descriptor passed over a socket is held by the queue it lies in; passed to itself, or round a
 * ring of sockets, each queue holds the next and none counts down to its close once the last descriptor a process
 * has is closed. So: the sockets every reference to which lies in a queue are looked at; those in the queue of a
 * socket someone still holds can be received, and are kept, with what lies in their queues in turn; what is left no
 * one can reach, and what lies in its queues is let go, which closes it.
 */
function collect(kernel: Kern): void {
  if (kernel.collecting) return;
  const count = new Map<Description, number>();
  for (const e of kernel.sockets ?? []) for (const d of flying(e)) if (d.kind === 'socket' && d.sock) count.set(d, (count.get(d) ?? 0) + 1);
  // Held by queues alone.
  const lost = new Set<Description>();
  for (const [d, n] of count) if (d.refs === n) lost.add(d);
  if (!lost.size) return;
  // Every other socket is someone's (a process's descriptor, a listener's connection not yet accepted): what lies in
  // its queue can still be received. A connection waiting on a listener is the listener's to give.
  const ends = (d: Description): Endpoint[] => [d.sock as Endpoint, ...(d.sock as Endpoint).backlog];
  const perhaps = new Set<Endpoint>([...lost].flatMap(ends));
  const kept = [...kernel.sockets ?? []].filter((e) => !perhaps.has(e));
  for (let e = kept.pop(); e; e = kept.pop()) for (const d of flying(e)) if (lost.delete(d)) kept.push(...ends(d));
  if (!lost.size) return;
  const freed: Description[] = [];
  for (const d of lost) for (const e of ends(d)) {
    freed.push(...flying(e));
    e.rights = [];
    if (e.rx instanceof Messages) for (const m of e.rx.list) m.rights = [];
  }
  kernel.collecting = true;
  try { for (const d of freed) d.release(); } finally { kernel.collecting = false; }
}

/** An address as the outside is told it: IPv4's four bytes where it is one (kept here as IPv6 holds it), else its sixteen. */
const asGiven = (ip: Uint8Array): Uint8Array => (mapped(ip) ? ip.slice(12) : ip.slice());

/** The far end of a stream that leaves the machine (parts.ts Far), over the two sockets it is made of. */
export class FarEnd implements Far {
  /** Called when the process wrote, shut its way or closed (`take` has more, or `gone`); and when it read (room for `give`). */
  onwrote: (() => void) | null = null;
  onroom: (() => void) | null = null;
  declare readonly near: Endpoint;
  declare readonly end: Endpoint;
  constructor(near: Endpoint, end: Endpoint) { this.near = near; this.end = end; }
  /** The connection is made: the process's connect ends well. */
  opened(): void {
    const s = this.near;
    if (s.closed || s.far !== this || s.state === 'connected') return;
    link(s, this.end);
    s.opening = false;
    s.events++;
    s.kernel.dirty = true;
  }
  /** It is not made: the process's connect fails with `errno` (Linux's: ECONNREFUSED 111, ENETUNREACH 101, ETIMEDOUT 110, EHOSTUNREACH 113). */
  refused(errno: number): void {
    const s = this.near;
    if (s.far !== this || s.state === 'connected') return;
    s.opening = false;
    s.far = null;
    s.error = errno;
    s.events++;
    s.kernel.dirty = true;
    this.end.close();
  }
  /** Bytes come from the far side: as many as the process's side has room for go in; how many. */
  give(bytes: Uint8Array): number {
    const s = this.near;
    if (s.closed || s.shut.rd || !(s.rx instanceof Pipe)) return bytes.length;
    const n = s.rx.write(bytes);
    s.arrived += n;
    if (n) { const t = traffic(s.kernel); t.bytes += n; t.packets++; s.kernel.dirty = true; }
    return n;
  }
  /** The far side sends no more: the process reads the end after what was given. */
  finish(): void {
    const e = this.end;
    if (e.writes) { e.writes = false; this.near.rx.writers--; this.near.rx.changes++; this.near.events++; this.near.kernel.dirty = true; }
  }
  /** The far side is gone, both ways. */
  close(): void {
    this.finish();
    this.end.close();
    this.near.kernel.dirty = true;
  }
  /** What the process wrote and has not been taken: up to `most` bytes of it (none: nothing waits). */
  take(most = 65536): Uint8Array {
    const rx = this.end.rx as Pipe;
    const out = rx.read(most);
    if (out.length) this.near.kernel.dirty = true;
    return out;
  }
  /** The process sends no more (it shut its way or closed), once what it wrote is taken. */
  get gone(): boolean { return !this.end.rx.writers && (this.end.rx as Pipe).size === 0; }
  /** The process has closed its end. */
  get closed(): boolean { return this.near.closed; }
}

/** Two ends of a connection, each reading what the other writes. */
function link(a: Endpoint, b: Endpoint): void {
  a.peer = b;
  b.peer = a;
  a.state = b.state = 'connected';
  // Each is one more writer of what the other reads, shut for writing before it connected or not: its peer sees the
  // end when it closes, as on Linux (where the shutting touches only the peer it has then).
  if (a.type !== SOCK.DGRAM) { a.rx.writers++; b.rx.writers++; a.writes = b.writes = true; }
}

/** The socket of descriptor `fd`. */
function socketOf(p: Proc, fd: bigint): Description & {sock: Endpoint} {
  const d = p.fds.get(N(fd));
  if (!d) return fail(E.BADF);
  if (d.kind !== 'socket' || !d.sock) return fail(ERR.NOTSOCK);
  return d as Description & {sock: Endpoint};
}

/** A new descriptor for `sock`, as its type's flags say (SOCK_NONBLOCK, SOCK_CLOEXEC). */
function install(p: Proc, sock: Endpoint, flags: number): number {
  const d = new Description('socket', {flags: flags & SOCK.NONBLOCK ? O_NONBLOCK : 0});
  d.sock = sock;
  const fd = p.fds.install(d, {cloexec: !!(flags & SOCK.CLOEXEC)});
  if (fd < 0) { sock.close(); fail(E.MFILE); }
  return fd;
}

/** The kind of socket (SOCK_*) a family makes for `raw` with `protocol`, or the error Linux gives. */
function kindOf(family: number, raw: number, protocol: number): number {
  const type = raw & ~(SOCK.NONBLOCK | SOCK.CLOEXEC);
  if (family === AF.UNIX) {
    if (type !== SOCK.STREAM && type !== SOCK.DGRAM && type !== SOCK.SEQPACKET) fail(ERR.SOCKTNOSUPPORT);
    if (protocol !== 0 && protocol !== AF.UNIX) fail(ERR.PROTONOSUPPORT);
    return type;
  }
  if (family === AF.NETLINK) {
    if (type !== SOCK.RAW && type !== SOCK.DGRAM) fail(ERR.SOCKTNOSUPPORT);
    if (protocol !== NETLINK.ROUTE && protocol !== NETLINK.SOCK_DIAG) fail(ERR.PROTONOSUPPORT);
    return type;
  }
  if (family !== AF.INET && family !== AF.INET6) fail(E.AFNOSUPPORT);
  // Raw sockets are root's in its own network (ping's): ICMP's, and ICMPv6's; an ICMP datagram one wants a group
  // allowed to ping (none is, as Linux's ping_group_range has it).
  if (type === SOCK.RAW) {
    if (protocol !== (family === AF.INET ? IPPROTO.ICMP : IPPROTO.ICMPV6)) fail(ERR.PROTONOSUPPORT);
    return type;
  }
  if (type === SOCK.DGRAM && (protocol === IPPROTO.ICMP || protocol === IPPROTO.ICMPV6)) fail(E.ACCES);
  if (type === SOCK.STREAM && protocol !== 0 && protocol !== IPPROTO.TCP) fail(ERR.PROTONOSUPPORT);
  if (type === SOCK.DGRAM && protocol !== 0 && protocol !== IPPROTO.UDP) fail(ERR.PROTONOSUPPORT);
  if (type !== SOCK.STREAM && type !== SOCK.DGRAM) fail(ERR.SOCKTNOSUPPORT);
  return type;
}

// ---- addresses ----

function unixName(raw: Uint8Array): Given {
  if (!raw.length) fail(E.INVAL);
  if (raw[0] === 0) return {abstract: [...raw.subarray(1)].join(','), bytes: raw};
  const end = raw.indexOf(0);
  const bytes = end < 0 ? raw : raw.subarray(0, end);
  return {path: utf8(bytes), bytes};
}

/**
 * The address at `address` (`length` bytes) for socket `s`: a local name ({path} or {abstract}, and its bytes), a
 * loopback one ({ip, port}), or {unspec} (AF_UNSPEC: a datagram socket's connect undoes its connection).
 */
function readAddress(p: Proc, s: Endpoint, address: bigint, length: bigint): Given {
  const len = N(length), at = N(address), v = p.view;
  if (len < 2) fail(E.INVAL);
  const family = v.getUint16(at, true);
  if (family === AF.UNSPEC && s.inet) return {unspec: true};
  if (s.netlink) {
    if (family !== AF.NETLINK || len < 12) fail(E.INVAL);
    return {portid: v.getUint32(at + 4, true), groups: v.getUint32(at + 8, true)};
  }
  if (s.family === AF.UNIX) {
    if (family !== AF.UNIX || len > 110) fail(E.INVAL);
    return unixName(p.bytes.slice(at + 2, at + len));
  }
  if (family === AF.INET && s.family === AF.INET) {
    if (len < 16) fail(E.INVAL);
    const [a, b, c, d] = p.bytes.subarray(at + 4, at + 8);
    return {ip: v4(a, b, c, d), port: v.getUint16(at + 2, false)};
  }
  if (family === AF.INET6 && s.family === AF.INET6) {
    if (len < 24) fail(E.INVAL);
    return {ip: p.bytes.slice(at + 8, at + 24), port: v.getUint16(at + 2, false)};
  }
  return fail(E.AFNOSUPPORT);
}

/** sockaddr for an address of socket `s`'s family (a local name, or {ip, port}; null: unnamed). */
function encode(s: Endpoint, a: Address | null): Uint8Array {
  if (s.netlink) {
    const out = new Uint8Array(12), v = new DataView(out.buffer);
    v.setUint16(0, AF.NETLINK, true);
    v.setUint32(4, a?.portid ?? 0, true);
    v.setUint32(8, a?.groups ?? 0, true);
    return out;
  }
  if (s.family === AF.UNIX) {
    const name = a?.bytes ?? null;
    const out = new Uint8Array(2 + (name ? name.length + (name[0] === 0 ? 0 : 1) : 0));
    out[0] = AF.UNIX;
    if (name) out.set(name, 2);
    return out;
  }
  const ip = a?.ip ?? new Uint8Array(16), port = a?.port ?? 0;
  const out = new Uint8Array(s.family === AF.INET ? 16 : 28), v = new DataView(out.buffer);
  v.setUint16(0, s.family, true);
  v.setUint16(2, port, false);
  if (s.family === AF.INET) out.set(ip.subarray(12), 4);
  else out.set(ip, 8);
  return out;
}

/** Write sockaddr `bytes` at `address`, as much as its length at `lengthAt` says there is room for, then its length. */
function writeName(p: Proc, address: bigint, lengthAt: bigint, bytes: Uint8Array | null): void {
  if (!N(address) || !N(lengthAt)) return;
  const have = p.view.getUint32(N(lengthAt), true);
  if (bytes) p.bytes.set(bytes.subarray(0, Math.min(have, bytes.length)), N(address));
  p.view.setUint32(N(lengthAt), bytes?.length ?? 0, true);
}

/** The local socket bound to `name`, or the error connecting to it gives. */
function namedBy(p: Proc, name: Given): Endpoint {
  if (name.abstract !== undefined) return p.ns.net.abstractSockets?.get(name.abstract) ?? fail(ERR.CONNREFUSED);
  // (a socket's name is connected to by one who may write to it)
  const r = walk(p, name.path || fail(E.NOENT), p.fs.pwd);
  const node = typeof r === 'number' ? fail(r) : r.node ?? fail(E.NOENT);
  if (!may(p.cred, node, MAY.WRITE)) fail(E.ACCES);
  return (node instanceof SocketName && node.endpoint) || fail(ERR.CONNREFUSED);
}

// ---- loopback ports ----

/** A network's ports for a protocol: port -> the sockets bound to it. */
function portsOf(net: Net, protocol: number): Map<number, Set<Endpoint>> {
  net.inetPorts ??= {[IPPROTO.TCP]: new Map(), [IPPROTO.UDP]: new Map()};
  return net.inetPorts[protocol];
}

/** Whether a socket bound to `ip` is reached at `target` (an exact address, or the wildcard of a family that takes it). */
function reachedAt(s: Endpoint, ip: Uint8Array, target: Uint8Array): boolean {
  if (same(ip, target)) return true;
  if (!isAny(ip)) return false;
  return s.family === AF.INET ? mapped(target) : !mapped(target) || !s.options.v6only;
}

/** Whether two sockets' bindings to one port overlap (what makes the second EADDRINUSE, unless both share it). */
function overlap(a: Endpoint, ip: Uint8Array, b: Endpoint): boolean {
  const bip = ipOf(b.local);
  if (same(ip, bip)) return true;
  return (isAny(ip) && reachedAt(a, ip, bip)) || (isAny(bip) && reachedAt(b, bip, ip));
}

/** Bind loopback socket `s` to `ip` and `port` (0: an ephemeral one). */
function bindInet(s: Endpoint, ip: Uint8Array, port: number): void {
  if (!isAny(ip) && !isLoopback(ip) && !isGroup(ip)) fail(ERR.ADDRNOTAVAIL);
  // (a loopback that is down has no address to bind to yet)
  if (!s.net.up && isLoopback(ip)) fail(ERR.ADDRNOTAVAIL);
  if (s.family === AF.INET6 && mapped(ip) && s.options.v6only) fail(ERR.ADDRNOTAVAIL);
  const table = portsOf(s.net, s.protocol);
  // Two may share a port that both say so of: SO_REUSEPORT; SO_REUSEADDR, for UDP, or for TCP while the other does
  // not listen (as Linux's inet_csk_bind_conflict).
  const shared = (o: Endpoint): boolean => (s.options.reuseport && o.options.reuseport)
    || (s.options.reuseaddr && o.options.reuseaddr && (s.type === SOCK.DGRAM || o.state !== 'listening'));
  const free = (n: number): boolean => [...(table.get(n) ?? [])].every((o) => o.closed || !overlap(s, ip, o) || shared(o));
  if (!port) {
    const [lo, hi] = EPHEMERAL, span = hi - lo + 1;
    const next = s.net.inetNext ?? lo;
    for (let k = 0; k < span && !port; k++) {
      const n = lo + ((next - lo + k) % span);
      if (free(n)) port = n;
    }
    if (!port) fail(ERR.ADDRINUSE);
    s.net.inetNext = port + 1 > hi ? lo : port + 1;
  } else if (!free(port)) fail(ERR.ADDRINUSE);
  let at = table.get(port);
  if (!at) table.set(port, (at = new Set()));
  at.add(s);
  s.port = {table, port};
  s.local = {ip, port};
}

/** Where a loopback socket's connection or datagram to `target` goes: this machine's own address, or nowhere. */
function reachable(s: Endpoint, target: Address): {ip: Uint8Array; port: number; outside?: Outside} {
  const given = ipOf(target);
  // To any address is to this machine's (Linux connects to its own).
  const ip = isAny(given) ? (mapped(given) || s.family === AF.INET ? LOOPBACK4 : LOOPBACK6) : given;
  // Not this machine's own: asked of the outside, where the machine has one and the socket is in the machine's own
  // network (a box in a network of its own has its loopback alone).
  const outside = s.kernel.outside;
  if (!isLoopback(ip) && outside && s.net.up && s.net === s.kernel.spaces.net && s.type !== SOCK.RAW) return {ip, port: target.port ?? 0, outside};
  if (!isLoopback(ip) || !s.net.up) fail(ERR.NETUNREACH);
  if (s.family === AF.INET6 && mapped(ip) && s.options.v6only) fail(ERR.NETUNREACH);
  return {ip, port: target.port ?? 0};
}

/**
 * The socket that takes what comes to `target`: a listener (TCP), or one bound there (UDP: one connected takes only
 * what comes `from` its peer); an exact address first.
 */
function boundAt(net: Net, protocol: number, target: {ip: Uint8Array; port: number}, listening: boolean, from: {ip: Uint8Array; port: number} | null = null): Endpoint | null {
  let wild: Endpoint | null = null;
  for (const s of portsOf(net, protocol).get(target.port) ?? []) {
    if (s.closed || (listening && s.state !== 'listening')) continue;
    if (from && s.remote && !(same(ipOf(s.remote), from.ip) && s.remote.port === from.port)) continue;
    const ip = ipOf(s.local);
    if (same(ip, target.ip)) return s;
    if (reachedAt(s, ip, target.ip)) wild ??= s;
  }
  return wild;
}

// ---- moving bytes ----

const nonblocking = (d: Description, flags: number): boolean => !!(d.flags & O_NONBLOCK) || !!(flags & MSG.DONTWAIT);

/** What a pipe holds, copied without taking it (MSG_PEEK). */
function peek(pipe: Pipe, into: Uint8Array, at: number, n: number): number {
  let done = 0;
  for (const page of pipe.pages) {
    if (done >= n) break;
    const k = Math.min(n - done, page.end - page.start);
    into.set(page.buf.subarray(page.start, page.start + k), at + done);
    done += k;
  }
  return done;
}

/**
 * Up to `length` bytes received by `d` into `into` at `at`: {n, size (the message's whole, for MSG_TRUNC), from (the
 * sender's address, as sockaddr bytes, or null), rights, creds}. Waits (Wait) as a read of a pipe does; MSG_WAITALL
 * waits for all of `length` on a stream, what came so far kept in the call's state.
 */
/**
 * What a receive took: how much, the message's whole, the sender's address, descriptors and credentials. `peeked`:
 * it was looked at and stays (MSG_PEEK), so its descriptors are still the message's own to keep.
 */
interface Received { n: number; size: number; from: Uint8Array | null; rights: Description[]; creds: Creds | null; peeked?: boolean }

function receive(p: Proc, d: Description & {sock: Endpoint}, into: Uint8Array, at: number, length: number, flags: number): Received {
  const s = d.sock, none: Received = {n: 0, size: 0, from: null, rights: [], creds: null};
  // Not connected: ENOTCONN, but a local stream's is EINVAL (as Linux's unix_stream_recvmsg says it).
  if (s.state === 'listening' || (s.connectionWanted && s.state !== 'connected')) fail(s.family === AF.UNIX && s.stream ? E.INVAL : ERR.NOTCONN);
  const wait = (): never => { if (nonblocking(d, flags)) fail(E.AGAIN); throw new Wait(); };
  // Shut for reading, what came before is still read; then it is at its end.
  if (s.rx instanceof Pipe) {
    const pipe = s.rx, state = p.call?.state ?? {};
    const done = state.done ?? 0;
    if (!pipe.size) {
      if (!pipe.writers || done || s.shut.rd) return {...none, n: done, size: done};
      wait();
    }
    // A read stops where descriptors came with a later part of the stream (as Linux keeps each send's apart).
    const next = s.rights.find((r) => r.at > s.consumed);
    const most = Math.min(length - done, next ? next.at - s.consumed : Infinity);
    if (flags & MSG.PEEK) {
      // Looked at, the descriptors that came with these bytes are handed over each time, and stay with them.
      const k = peek(pipe, into, at + done, most);
      const seen = s.rights.filter((x) => x.at >= s.consumed && x.at < s.consumed + k).flatMap((x) => x.descs);
      return {...none, n: done + k, rights: seen, creds: s.peer?.creds ?? null, peeked: true};
    }
    const k = pipe.readInto(into, at + done, most);
    const from = s.consumed;
    s.consumed += k;
    // (a stream that left the machine: there is room for what its far end has to give)
    if (k && s.far) s.far.onroom?.();
    const rights: Description[] = [];
    for (const r of s.rights.filter((x) => x.at >= from && x.at < s.consumed)) { rights.push(...r.descs); s.rights.splice(s.rights.indexOf(r), 1); }
    const got = done + k;
    if ((flags & MSG.WAITALL) && got < length && pipe.writers && !rights.length) { state.done = got; p.kernel.dirty = true; wait(); }
    // (A stream's sender is its peer: a local one's name; a TCP one's is not said, as Linux leaves it.)
    return {n: got, size: got, from: s.inet ? null : encode(s, s.remote), rights, creds: s.peer?.creds ?? null};
  }
  const q = s.rx;
  if (s.inet) pendingError(s);
  if (!q.list.length) {
    // A packet socket's peer gone, or itself shut for reading, is its end. A datagram socket waits on; shut for
    // reading it has no more to wait for (0), and one that does not wait is told so as ever (EAGAIN): Linux's own.
    if (s.type === SOCK.SEQPACKET && (!q.writers || s.shut.rd)) return none;
    if (s.shut.rd && !nonblocking(d, flags)) return none;
    wait();
  }
  const peeked = !!(flags & MSG.PEEK), m = peeked ? q.list[0] : q.shift();
  const n = Math.min(length, m.bytes.length);
  into.set(m.bytes.subarray(0, n), at);
  return {n, size: m.bytes.length, from: encode(s, m.from), rights: m.rights, creds: m.creds, peeked};
}

/** A peer that is gone: SIGPIPE (unless MSG_NOSIGNAL), and EPIPE; what was sent before it counts. */
function broken(p: Proc, flags: number, done: number): number {
  if (!(flags & MSG.NOSIGNAL)) send(p.kernel, p, SIG.PIPE, {code: SI.USER, pid: p.pid, uid: 0}, p.task);
  if (done) return done;
  return fail(E.PIPE);
}

/**
 * A datagram from loopback socket `s` to `target`, as UDP's: to the socket bound there, or lost. None there, a
 * connected sender is told (ECONNREFUSED at its next call, as the port-unreachable that comes back tells it on
 * Linux); a receiver with no room drops it (a UDP sender never waits on its receiver).
 */
function datagram(p: Proc, s: Endpoint, data: Uint8Array, target: Address): number {
  if (data.length > (s.family === AF.INET ? 65507 : 65527)) fail(ERR.MSGSIZE);
  const to = reachable(s, target);
  if (!s.local) bindInet(s, s.family === AF.INET ? ANY4 : ANY6, 0);
  // Past the machine: the outside's to answer, and what comes back is from where it was sent.
  if (to.outside) {
    const t = traffic(p.kernel);
    t.bytes += data.length;
    t.packets++;
    to.outside.datagram({ip: asGiven(to.ip), port: to.port}, data.slice(), (bytes) => {
      if (s.closed || !(s.rx instanceof Messages) || !s.rx.fits(bytes.length)) return;
      s.rx.push({bytes: bytes.slice(), from: {ip: to.ip, port: to.port}, rights: [], creds: s.creds});
      s.events++;
      s.kernel.dirty = true;
    });
    return data.length;
  }
  const own = ipOf(s.local);
  const from = {ip: isAny(own) ? (mapped(to.ip) ? LOOPBACK4 : LOOPBACK6) : own, port: s.local?.port ?? 0};
  const r = boundAt(p.ns.net, IPPROTO.UDP, to, false, from);
  if (!r) {
    if (s.remote) { s.error = ERR.CONNREFUSED; s.events++; }
    return data.length;
  }
  const t = traffic(p.kernel);
  t.bytes += data.length;
  t.packets++;
  // (Shut for reading, it takes them still: UDP does not look, and what came is read as ever.)
  if (r.rx instanceof Messages && r.rx.fits(data.length)) r.rx.push({bytes: data.slice(), from, rights: [], creds: s.creds});
  return data.length;
}

/** A UDP socket's pending error, taken (it is said once). */
function pendingError(s: Endpoint): void {
  const e = s.error;
  s.error = 0;
  if (e) { s.events++; fail(e); }
}

// ---- ICMP over loopback ----

/** The Internet checksum of `bytes` (and `sum` so far): ones' complement of the ones' complement sum of its words. */
function checksum(bytes: Uint8Array, sum = 0): number {
  for (let k = 0; k + 1 < bytes.length; k += 2) sum += (bytes[k] << 8) | bytes[k + 1];
  if (bytes.length & 1) sum += bytes[bytes.length - 1] << 8;
  while (sum > 0xffff) sum = (sum & 0xffff) + (sum >>> 16);
  return ~sum & 0xffff;
}
/** ICMPv6's checksum of `icmp` from `src` to `dst`: over its pseudo-header too. */
function checksum6(src: Uint8Array, dst: Uint8Array, icmp: Uint8Array): number {
  const pseudo = new Uint8Array(40 + icmp.length);
  pseudo.set(src, 0);
  pseudo.set(dst, 16);
  new DataView(pseudo.buffer).setUint32(32, icmp.length, false);
  pseudo[39] = IPPROTO.ICMPV6;
  pseudo.set(icmp, 40);
  pseudo[42] = pseudo[43] = 0;
  return checksum(pseudo);
}
let packetIds = 1;
/** An IPv4 header for `icmp` from `src` to `dst` (both 16-byte, v4-mapped), as a raw socket reads it before. */
function ipv4(src: Uint8Array, dst: Uint8Array, icmp: Uint8Array, dontFragment: boolean): Uint8Array {
  const h = new Uint8Array(20), v = new DataView(h.buffer);
  h[0] = 0x45;
  v.setUint16(2, 20 + icmp.length, false);
  v.setUint16(4, packetIds++ & 0xffff, false);
  if (dontFragment) h[6] = 0x40;
  h[8] = HOPS;
  h[9] = IPPROTO.ICMP;
  h.set(src.subarray(12), 12);
  h.set(dst.subarray(12), 16);
  v.setUint16(10, checksum(h), false);
  const out = new Uint8Array(20 + icmp.length);
  out.set(h);
  out.set(icmp, 20);
  return out;
}

/** An ICMP message of `family` arriving on lo from `src` for `dst`: to each raw socket that takes it (as Linux's raw_v4_input). */
function arrive(kernel: Kern, net: Net, family: number, icmp: Uint8Array, src: Uint8Array, dst: Uint8Array, request: boolean): void {
  const t = traffic(kernel);
  t.packets++;
  t.bytes += icmp.length + (family === AF.INET ? 20 : 40);
  const wire = family === AF.INET ? ipv4(src, dst, icmp, request) : null;
  for (const r of kernel.sockets ?? []) {
    if (r.closed || r.net !== net || r.type !== SOCK.RAW || r.family !== family || r.shut.rd || !(r.rx instanceof Messages)) continue;
    if (r.local && !isAny(ipOf(r.local)) && !same(ipOf(r.local), dst)) continue;
    if (r.remote && !same(ipOf(r.remote), src)) continue;
    const type = icmp[0];
    if (r.filter && (typeof r.filter === 'number' ? type < 32 && r.filter & (1 << type) : r.filter[type >> 3] & (1 << (type & 7)))) continue;
    const bytes = wire ?? icmp.slice();
    if (r.rx.fits(bytes.length)) r.rx.push({bytes, from: {ip: src, port: 0}, rights: [], creds: null});
  }
}

/** ICMP sent by raw socket `s` to `target`: it arrives on lo, and an echo request is answered (as icmp_echo). */
function icmp(s: Endpoint, data: Uint8Array, target: Address | null): number {
  if (!target) return fail(ERR.DESTADDRREQ);
  const to = reachable(s, target), v4 = s.family === AF.INET;
  const src = s.local && !isAny(ipOf(s.local)) ? ipOf(s.local) : v4 ? LOOPBACK4 : LOOPBACK6;
  const message = data.slice();
  // ICMPv6's checksum is the kernel's to make; ICMP's, the sender's.
  if (!v4 && message.length >= 4) new DataView(message.buffer).setUint16(2, checksum6(src, to.ip, message), false);
  arrive(s.kernel, s.net, s.family, message, src, to.ip, true);
  const ECHO = v4 ? 8 : 128;
  if (message.length >= 8 && message[0] === ECHO && message[1] === 0) {
    const reply = message.slice();
    reply[0] = v4 ? 0 : 129;
    reply[2] = reply[3] = 0;
    new DataView(reply.buffer).setUint16(2, v4 ? checksum(reply) : checksum6(to.ip, src, reply), false);
    arrive(s.kernel, s.net, s.family, reply, to.ip, src, false);
  }
  return data.length;
}

// ---- netlink ----

/**
 * A netlink socket's port, among its protocol's own (Linux keeps a table for each: the same number is free under
 * another): the one asked for, or (0) its process's pid if free, else one of the kernel's own.
 */
function bindNetlink(p: Proc, s: Endpoint, portid: number, groups: number): void {
  const all = (p.ns.net.netlinkPorts ??= new Map());
  let ports = all.get(s.protocol);
  if (!ports) all.set(s.protocol, ports = new Map());
  if (!portid) {
    portid = p.pid;
    for (let n = 0xfffff000; ports.has(portid); n--) portid = n >>> 0;
  } else if (ports.has(portid)) fail(ERR.ADDRINUSE);
  ports.set(portid, s);
  s.local = {portid, groups};
}

/** A netlink request from `s`: the kernel's answers come back to it at once (nothing changes, so none is an event). */
function netlinkSend(p: Proc, s: Endpoint, data: Uint8Array, to: Address | null): number {
  if (!s.local) bindNetlink(p, s, 0, 0);
  const target = to ?? s.remote;
  // To another socket rather than the kernel: none takes it here.
  if (target?.portid) fail(ERR.CONNREFUSED);
  for (const bytes of answer(p.kernel, s.protocol, s.local?.portid ?? 0, data)) {
    if (s.rx instanceof Messages && s.rx.fits(bytes.length)) s.rx.push({bytes, from: {portid: 0, groups: 0}, rights: [], creds: null});
  }
  return data.length;
}

/** Send `data` from `d` (to `to`, an address, for a datagram socket not connected), with descriptors `rights`: how much went. */
function transmit(p: Proc, d: Description & {sock: Endpoint}, data: Uint8Array, flags: number, to: Given | null = null, rights: Description[] = []): number {
  const s = d.sock, wait = (): never => { if (nonblocking(d, flags)) fail(E.AGAIN); throw new Wait(); };
  if (rights.length && !(s.family === AF.UNIX)) fail(E.INVAL);
  if (s.netlink) return netlinkSend(p, s, data, to);
  if (s.type === SOCK.RAW) { pendingError(s); return icmp(s, data, to ?? s.remote); }
  const own = () => rights.map((r) => { if (r.kind === 'socket') p.kernel.socketsPassed = true; return r.retain(); });
  if (s.type === SOCK.DGRAM) {
    if (s.inet) {
      pendingError(s);
      if (s.shut.wr) return broken(p, flags, 0);
      const target = to ?? s.remote;
      if (!target) return fail(ERR.DESTADDRREQ);
      return datagram(p, s, data, target);
    }
    // In Linux's order (unix_dgram_sendmsg). Too long; then, shut for writing, it sends nothing more: EPIPE and no
    // SIGPIPE (a stream's send alone raises one).
    if (data.length > MESSAGE_ROOM) fail(ERR.MSGSIZE);
    if (s.shut.wr) fail(E.PIPE);
    const target = to ? namedBy(p, to) : s.peer;
    if (!target) return fail(ERR.NOTCONN);
    // Its peer closed: refused once, and it is connected to nothing from then on (ENOTCONN).
    if (target.closed) {
      if (s.peer === target) { s.peer = null; s.remote = null; s.state = 'unconnected'; s.events++; }
      fail(ERR.CONNREFUSED);
    }
    if (target.type !== SOCK.DGRAM) fail(ERR.PROTOTYPE);
    // Connected to another, it takes nothing from this one.
    if (target.peer && target.peer !== s) fail(E.PERM);
    // Shut for reading, nothing reaches it.
    if (target.shut.rd) fail(E.PIPE);
    if (!(target.rx instanceof Messages)) return fail(ERR.PROTOTYPE);
    if (!target.rx.fits(data.length)) wait();
    target.rx.push({bytes: data.slice(), from: s.local, rights: own(), creds: s.creds});
    return data.length;
  }
  // A local stream takes no address to send to; a packet socket's and TCP's is not looked at.
  if (to && !s.inet && s.stream) fail(s.state === 'connected' ? ERR.ISCONN : E.OPNOTSUPP);
  if (s.state !== 'connected') return s.inet ? broken(p, flags, 0) : fail(ERR.NOTCONN);
  const state = p.call?.state ?? {}, done = state.done ?? 0;
  if (s.type === SOCK.SEQPACKET && data.length > MESSAGE_ROOM) fail(ERR.MSGSIZE);
  // Shut for writing, or its peer gone or shut for reading: a stream's send raises SIGPIPE; a packet socket's is
  // refused without one, as a local datagram's.
  const gone = (): number => (s.type === SOCK.SEQPACKET ? fail(E.PIPE) : broken(p, flags, done));
  if (s.shut.wr) return gone();
  const peer = s.peer;
  if (!peer || !peer.rx.readers) return gone();
  if (s.type === SOCK.SEQPACKET) {
    if (!(peer.rx instanceof Messages)) return fail(ERR.PROTOTYPE);
    if (!peer.rx.fits(data.length)) wait();
    peer.rx.push({bytes: data.slice(), from: s.local, rights: own(), creds: s.creds});
    return data.length;
  }
  // A stream: what fits, then the rest once there is room (all of it unless it does not wait).
  if (!(peer.rx instanceof Pipe)) return fail(ERR.PROTOTYPE);
  const wrote = done + peer.rx.write(data.subarray(done));
  // Its descriptors go with the first byte it takes, where that byte lies, and once: a send that took none (the
  // peer full, nothing to send) passes none, however often it is asked again, and one that waited and goes on
  // has passed them already (kept in the call's own state, not read off how much went).
  if (rights.length && wrote > done && !state.passed) {
    peer.rights.push({at: peer.arrived, descs: own()});
    state.passed = true;
  }
  peer.arrived += wrote - done;
  if (s.inet && wrote > done) { const t = traffic(p.kernel); t.bytes += wrote - done; t.packets++; }
  // (a stream that left the machine: whoever holds its far end has something to take)
  if (s.far && wrote > done) s.far.onwrote?.();
  if (wrote === data.length) return wrote;
  if (nonblocking(d, flags)) return wrote || fail(E.AGAIN);
  if (wrote > done) p.kernel.dirty = true;
  state.done = wrote;
  throw new Wait();
}

// ---- for sys-file.ts ----

/** read and readv of a socket: recv without flags. */
export function read(p: Proc, d: Description, into: Uint8Array, at: number, length: number): number {
  const r = receive(p, d as Description & {sock: Endpoint}, into, at, length, 0);
  // Descriptors that came with what a plain read took are let go (as Linux drops them).
  if (!r.peeked) for (const x of r.rights) x.release();
  return r.n;
}
/** write and writev of a socket: send without flags. */
export const write = (p: Proc, d: Description, data: Uint8Array): number => transmit(p, d as Description & {sock: Endpoint}, data, 0);

/** What a socket is ready for, as poll's bits. */
export function ready(d: Description): number {
  const s = d.sock!;
  if (s.state === 'listening') return s.backlog.length ? POLL.IN : 0;
  let r = 0;
  const has = s.rx instanceof Pipe ? s.rx.size > 0 : s.rx.list.length > 0;
  if (has) r |= POLL.IN;
  if (!s.connectionWanted) {
    const target = s.peer;
    if (!target || target.closed || target.rx.writable) r |= POLL.OUT;
    return s.error ? r | POLL.ERR : r;
  }
  // A stream being made past the machine is ready for nothing yet; one refused, for its error.
  if (s.opening) return r;
  if (s.state !== 'connected') return r | POLL.OUT | POLL.HUP | (s.error && s.connectionWanted ? POLL.ERR : 0);
  const ended = !s.rx.writers || s.shut.rd;
  if (ended) r |= POLL.IN | POLL.RDHUP;
  const gone = !s.peer || !s.peer.rx.readers || s.shut.wr;
  if (gone || s.peer?.rx.writable) r |= POLL.OUT;
  if (ended && gone) r |= POLL.HUP;
  return r;
}

export const changes = (d: Description): number => d.sock?.changes ?? 0;

/** fstat of a socket. */
export const stat = (d: Description) => ({mode: S_IFSOCK | 0o777, ino: d.sock?.ino ?? 0, nlink: 1, uid: 0, gid: 0, mtime: epoch(), isFile: false, isDir: false, isLink: false});

/** A socket's ioctl (FIONREAD aside, sys-file.ts's): SIOCOUTQ, and what an interface is (net-view.ts). */
export function control(p: Proc, _d: Description, request: number, arg: number): number {
  if (request === 0x5411) { p.view.setInt32(arg, 0, true); return 0; } // SIOCOUTQ: lo has taken it all
  const r = interfaceControl(p, request, arg, p.ns.net, capable(p.cred, CAP.NET_ADMIN, p.ns.net.owner));
  if (r === true) return 0;
  return fail(r === false ? E.NOTTY : -r);
}

/** FIONREAD (SIOCINQ): a stream's bytes waiting, or the next datagram's size. */
export const pending = (d: Description): number => {
  const rx = d.sock?.rx;
  return !rx ? 0 : rx instanceof Pipe ? rx.size : rx.list[0]?.bytes.length ?? 0;
};

// ---- the calls ----

/** The iovecs at `address`: [[base, length]]. */
function vectors(view: DataView, address: number, count: number, limit = 0x7ffff000): [number, number][] {
  if (count < 0 || count > 1024) fail(E.INVAL);
  const out: [number, number][] = [];
  // (As Linux takes an iovec in: a negative length is EINVAL, and together they are at most MAX_RW_COUNT.)
  let left = limit;
  for (let k = 0; k < count; k++) {
    const length = view.getBigInt64(address + k * 16 + 8, true);
    if (length < 0n) fail(E.INVAL);
    const n = Math.min(Number(length), left);
    left -= n;
    out.push([Number(view.getBigUint64(address + k * 16, true)), n]);
  }
  return out;
}

/** The descriptors and credentials a msghdr's control data carries (SCM_RIGHTS, SCM_CREDENTIALS). */
function controls(p: Proc, view: DataView, at: number, length: number): Description[] {
  const rights: Description[] = [];
  for (let off = 0; off + 16 <= length;) {
    const len = Number(view.getBigUint64(at + off, true)), level = view.getInt32(at + off + 8, true), type = view.getInt32(at + off + 12, true);
    if (len < 16 || off + len > length) fail(E.INVAL);
    if (level === SOL_SOCKET && type === SCM.RIGHTS) {
      for (let k = 16; k + 4 <= len; k += 4) {
        const d = p.fds.get(view.getInt32(at + off + k, true));
        rights.push(d ?? fail(E.BADF));
      }
      if (rights.length > RIGHTS_MOST) fail(E.INVAL);
    } else if (!(level === SOL_SOCKET && type === SCM.CREDENTIALS)) fail(E.INVAL);
    off += (len + 7) & ~7;
  }
  return rights;
}

/** The address a datagram is sent to, when one is given (TCP's is not looked at; a local stream's is an error). */
function destination(p: Proc, s: Endpoint, address: bigint, length: bigint): Given | null {
  if (!N(address) || !N(length) || (s.inet && s.stream)) return null;
  const a = readAddress(p, s, address, length);
  return a.unspec ? null : a;
}

function sendmsg(p: Proc, fd: bigint, msg: bigint, flags: bigint): number {
  const d = socketOf(p, fd), at = N(msg), v = p.view;
  const nameAt = Number(v.getBigUint64(at, true)), nameLen = v.getUint32(at + 8, true);
  const iov = vectors(v, Number(v.getBigUint64(at + 16, true)), Number(v.getBigUint64(at + 24, true)));
  // (What is to be sent is the guest's memory, before room is made for it.)
  for (const [b, l] of iov) within(p, b, l);
  const control = Number(v.getBigUint64(at + 32, true)), controlLen = Number(v.getBigUint64(at + 40, true));
  const rights = control && controlLen ? controls(p, v, control, controlLen) : [];
  const total = iov.reduce((n, [, l]) => n + l, 0), data = new Uint8Array(total);
  let off = 0;
  for (const [b, l] of iov) { data.set(p.bytes.subarray(b, b + l), off); off += l; }
  return transmit(p, d, data, N(flags), destination(p, d.sock, BigInt(nameAt), BigInt(nameLen)), rights);
}

/** `length` bytes at `at` are the guest's own memory, or EFAULT: asked before anything is taken that would be lost with it. */
function within(p: Proc, at: number, length: number): void {
  if (!(at >= 0 && length >= 0 && at + length <= p.bytes.length)) fail(E.FAULT);
}

function recvmsg(p: Proc, fd: bigint, msg: bigint, flags: bigint): number {
  const d = socketOf(p, fd), at = N(msg), v = p.view, f = N(flags);
  // Where it is to be put is looked at before anything is taken: a message taken off its queue and then not
  // written out (a place outside the guest's memory) would be gone, and the descriptors that came with it kept by
  // no one. The header, the places for its bytes, for who sent it and for its control data: each the guest's, or EFAULT.
  within(p, at, 56);
  const iovAt = Number(v.getBigUint64(at + 16, true)), iovCount = Number(v.getBigUint64(at + 24, true));
  if (iovCount < 0 || iovCount > 1024) fail(E.INVAL);
  within(p, iovAt, iovCount * 16);
  const iov = vectors(v, iovAt, iovCount);
  for (const [b, l] of iov) within(p, b, l);
  const nameAt = Number(v.getBigUint64(at, true)), nameRoom = nameAt ? v.getUint32(at + 8, true) : 0;
  within(p, nameAt, nameRoom);
  const control = Number(v.getBigUint64(at + 32, true)), room = control ? Number(v.getBigUint64(at + 40, true)) : 0;
  within(p, control, room);
  return receiveMessage(p, d, f, {at, iov, nameAt, nameRoom, control, room}, {
    bytes: (address, data) => p.bytes.set(data, address),
    u32: (address, value) => v.setUint32(address, value, true),
    u64: (address, value) => v.setBigUint64(address, value, true),
  });
}

interface MessageTarget { at: number; iov: [number, number][]; nameAt: number; nameRoom: number; control: number; room: number }
interface MessageWriter {
  bytes(address: number, value: Uint8Array): void;
  u32(address: number, value: number): void;
  u64(address: number, value: bigint): void;
}

function receiveMessage(p: Proc, d: Description & {sock: Endpoint}, f: number, target: MessageTarget, writer: MessageWriter): number {
  // (Room is made for no more than a socket holds at once: what is asked for may be all the guest's memory.)
  const total = Math.min(target.iov.reduce((n, [, l]) => n + l, 0), MAPPED_COPY_LIMIT), buf = new Uint8Array(total);
  const r = receive(p, d, buf, 0, total, f & ~MSG.WAITALL);
  // What came is this call's to hand on or to let go, whatever happens from here: the descriptors still held for
  // the message (one looked at keeps its own), and those made this process's already.
  let held = r.peeked ? [] : r.rights;
  const made: number[] = [];
  try {
    return received(p, d, r, f, target, buf, writer, made, () => { held = []; });
  } catch (e) {
    for (const x of held) x.release();
    for (const n of made) p.fds.close(n);
    throw e;
  }
}

/** recvmsg's second half: what `receive` took (`r`) written out to the guest (`made`: the descriptors installed; `handed`: called once the message's own hold on them is let go). */
function received(p: Proc, d: Description & {sock: Endpoint}, r: Received, f: number, target: MessageTarget, buf: Uint8Array,
    writer: MessageWriter, made: number[], handed: () => void): number {
  const {at, iov, nameAt, nameRoom, control, room} = target;
  let off = 0;
  for (const [b, l] of iov) { if (off >= r.n) break; const k = Math.min(l, r.n - off); writer.bytes(b, buf.subarray(off, off + k)); off += k; }
  if (nameAt) {
    if (r.from) writer.bytes(nameAt, r.from.subarray(0, Math.min(nameRoom, r.from.length)));
    writer.u32(at + 8, r.from?.length ?? 0);
  }
  // Control data, in Linux's order: the sender's credentials if asked, then the descriptors that came.
  let used = 0, outFlags = r.size > r.n && !d.sock.stream ? MSG.TRUNC : 0;
  // One piece, as Linux's put_cmsg writes it: cut short where the room ends, its length saying how much is there
  // (and MSG_CTRUNC that some is not); none at all where its header has no room.
  const put = (type: number, words: number[], level = SOL_SOCKET): void => {
    const left = control ? room - used : 0, len = 16 + 4 * words.length;
    if (left < 16) { outFlags |= MSG.CTRUNC; return; }
    if (left < len) outFlags |= MSG.CTRUNC;
    const body = new Uint8Array(new Int32Array(words).buffer), fit = Math.min(len, left);
    writer.u64(control + used, BigInt(fit));
    writer.u32(control + used + 8, level);
    writer.u32(control + used + 12, type);
    writer.bytes(control + used + 16, body.subarray(0, fit - 16));
    used += Math.min((len + 7) & ~7, left);
  };
  const creds = r.creds;
  if (d.sock.options.passcred && creds) put(SCM.CREDENTIALS, [nrIn(p.kernel.numbers, p.pidns, creds.pid), shownIn(p.cred.ns, creds.uid), shownIn(p.cred.ns, creds.gid, true)]);
  if (r.rights.length) {
    // As many as the room left can say and as there are descriptors left for, the first of them, each now one of
    // this process's (Linux's scm_detach_fds). The rest go with the message, and the call says so (MSG_CTRUNC).
    const fits = control ? Math.max(0, Math.floor((room - used - 16) / 4)) : 0;
    for (const x of r.rights.slice(0, fits)) {
      const fd = p.fds.install(x, {cloexec: !!(f & MSG.CMSG_CLOEXEC)});
      if (fd < 0) break;
      made.push(fd);
    }
    // A message taken lets its own hold on them go; one looked at keeps it, for whoever takes it.
    if (!r.peeked) { for (const x of r.rights) x.release(); handed(); }
    if (made.length < r.rights.length) outFlags |= MSG.CTRUNC;
    if (made.length) put(SCM.RIGHTS, made);
  }
  // Over lo a packet has gone no hop: the TTL and hop limit it was sent with.
  if (d.sock.inet && !d.sock.stream && d.sock.options.recvttl && d.sock.family === AF.INET) put(IP_TTL, [HOPS], SOL.IP);
  if (d.sock.inet && !d.sock.stream && d.sock.options.recvhops) put(IPV6_HOPLIMIT, [HOPS], SOL.IPV6);
  writer.u64(at + 40, BigInt(used));
  writer.u32(at + 48, outFlags);
  return f & MSG.TRUNC && !d.sock.stream ? r.size : r.n;
}

/** A loopback address's IP (an address of another family has none: EINVAL, as Linux says to a mismatch). */
const ipOf = (a: Address | null): Uint8Array => a?.ip ?? fail(E.INVAL);

/** accept4: the next connection waiting, a descriptor of its own, its peer's name told. */
function accept(p: Proc, fd: bigint, address: bigint, lengthAt: bigint, flags: bigint): number {
  const d = socketOf(p, fd), s = d.sock;
  if (s.state !== 'listening') fail(E.INVAL);
  const server = s.backlog.shift();
  // None waiting: it waits; shut for reading meanwhile (what wakes an accept), none will come (EINVAL, Linux's).
  if (!server) { if (d.flags & O_NONBLOCK) fail(E.AGAIN); if (s.shut.rd) fail(E.INVAL); throw new Wait(); }
  s.events++;
  const n = install(p, server, N(flags));
  writeName(p, address, lengthAt, encode(server, server.remote));
  return n;
}

/** connect of a stream socket to a listener: its other end queued for accept (named as the listener, its peer's credentials the caller's). */
function connectStream(p: Proc, d: Description, s: Endpoint, target: Given): number {
  // AF_UNSPEC: a TCP socket not connected stays so.
  if (target.unspec) return s.state !== 'connected' ? 0 : fail(ERR.ISCONN);
  // A connect it did not wait for is told its end once (0), as Linux's next connect tells it; then: connected.
  // One being made past the machine: still being made (waited for, or said to be under way); made; or refused.
  if (s.opening) { if (d.flags & O_NONBLOCK) fail(ERR.ALREADY); throw new Wait(); }
  if (s.far && s.state === 'connected' && s.connecting) { s.connecting = false; return 0; }
  if (s.error && s.state !== 'connected' && s.inet) { const e = s.error; s.error = 0; s.connecting = false; fail(e); }
  if (s.connecting) { s.connecting = false; return 0; }
  if (s.state === 'connected') fail(ERR.ISCONN);
  if (s.state === 'listening') fail(E.INVAL);
  let listener: Endpoint, at: {ip: Uint8Array; port: number; outside?: Outside} | null = null;
  if (s.inet) {
    at = reachable(s, target);
    if (at.outside) {
      // Its far end is the outside's to make: a socket of the kernel's own that no process holds.
      if (!s.local) bindInet(s, mapped(at.ip) ? ANY4 : ANY6, 0);
      const end = new Endpoint(p.kernel, s.family, s.type, p);
      end.local = {ip: at.ip, port: at.port};
      end.remote = s.local;
      s.remote = end.local;
      const far = s.far = new FarEnd(s, end);
      s.opening = true;
      at.outside.connect(far, {ip: asGiven(at.ip), port: at.port});
      // (answered at once, where whoever answers already knows)
      if (!s.opening) { if (s.state === 'connected') return 0; const e = s.error; s.error = 0; fail(e || ERR.CONNREFUSED); }
      if (d.flags & O_NONBLOCK) { s.connecting = true; fail(ERR.INPROGRESS); }
      throw new Wait();
    }
    listener = boundAt(p.ns.net, IPPROTO.TCP, at, true) ?? fail(ERR.CONNREFUSED);
  } else {
    listener = namedBy(p, target);
    if (listener.type !== s.type) fail(ERR.PROTOTYPE);
    // (A listener shut for reading takes no more.)
    if (listener.state !== 'listening' || listener.closed || listener.shut.rd) fail(ERR.CONNREFUSED);
  }
  if (listener.backlog.length >= listener.backlogMost) { if (d.flags & O_NONBLOCK) fail(E.AGAIN); throw new Wait(); }
  // A client not bound takes a port of its own, at its family's loopback address (the source Linux's `lo` gives).
  if (at && !s.local) bindInet(s, mapped(at.ip) ? LOOPBACK4 : LOOPBACK6, 0);
  const server = new Endpoint(p.kernel, listener.family, s.type, p);
  server.creds = listener.creds;
  server.options = {...listener.options};
  server.local = at ? {ip: at.ip, port: at.port} : listener.local;
  server.remote = s.local;
  s.remote = server.local;
  link(s, server);
  listener.backlog.push(server);
  listener.events++;
  s.events++;
  // A TCP connect that does not wait says it is under way (it is done already: the connection is this machine's own).
  if (s.inet && (d.flags & O_NONBLOCK)) { s.connecting = true; fail(ERR.INPROGRESS); }
  return 0;
}

export const NET_CALLS: Calls = {
  41(domain, type, protocol) { // socket
    const family = N(domain);
    const t = kindOf(family, N(type), N(protocol));
    return install(this, new Endpoint(this.kernel, family, t, this, t === SOCK.RAW || family === AF.NETLINK ? N(protocol) : null), N(type));
  },
  53(domain, type, protocol, sv) { // socketpair: the local family's alone
    const family = N(domain);
    if (family === AF.INET || family === AF.INET6 || family === AF.NETLINK) { kindOf(family, N(type), N(protocol)); fail(E.OPNOTSUPP); }
    if (family !== AF.UNIX) fail(E.AFNOSUPPORT);
    const t = kindOf(family, N(type), N(protocol));
    // Where the pair is told, and room for both its descriptors, are looked at before anything is made: one refused
    // here (EFAULT, EMFILE) leaves no socket in the kernel and no descriptor behind, not one end of two.
    within(this, N(sv), 8);
    const first = this.fds.lowest();
    if (first < 0 || this.fds.lowest(first + 1) < 0) fail(E.MFILE);
    const a = new Endpoint(this.kernel, family, t, this), b = new Endpoint(this.kernel, family, t, this);
    link(a, b);
    const fa = install(this, a, N(type)), fb = install(this, b, N(type));
    this.view.setInt32(N(sv), fa, true);
    this.view.setInt32(N(sv) + 4, fb, true);
    return 0;
  },
  49(fd, address, length) { // bind
    const s = socketOf(this, fd).sock;
    const a = readAddress(this, s, address, length);
    // A netlink socket bound again keeps its port and takes the groups it names (none of which says anything here).
    if (s.netlink) {
      if (!s.local) bindNetlink(this, s, a.portid ?? 0, a.groups ?? 0);
      else if (a.portid && a.portid !== s.local.portid) fail(E.INVAL);
      else s.local.groups = a.groups;
      return 0;
    }
    if (s.local && (s.inet || s.local.bytes)) fail(E.INVAL);
    if (a.unspec) fail(E.AFNOSUPPORT);
    // A raw socket's address is what it takes packets for; it holds no port.
    if (s.type === SOCK.RAW) {
      const ip = ipOf(a);
      if (!isAny(ip) && (!isLoopback(ip) || !s.net.up)) fail(ERR.ADDRNOTAVAIL);
      s.local = {ip, port: 0};
      return 0;
    }
    if (s.inet) { bindInet(s, ipOf(a), a.port ?? 0); return 0; }
    if (a.abstract !== undefined) {
      const all = (this.ns.net.abstractSockets ??= new Map());
      if (all.has(a.abstract)) fail(ERR.ADDRINUSE);
      all.set(a.abstract, s);
      s.abstract = a.abstract;
    } else {
      // Its name is made where it is bound, as any file is made: in a directory that is there, written to, and the caller's to write.
      const found = walk(this, a.path || fail(E.NOENT), this.fs.pwd, 0);
      const r = typeof found === 'number' ? fail(found) : found;
      if (r.node) fail(ERR.ADDRINUSE);
      if (r.parent.lies === false) fail(E.NOENT);
      if (r.up.flags & MNT.RDONLY || r.up.sb.readonly) fail(E.ROFS);
      if (!may(this.cred, r.parent, MAY.WRITE | MAY.EXEC)) fail(E.ACCES);
      const node = new SocketName(0o777 & ~this.umask);
      node.uid = this.cred.fsuid, node.gid = this.cred.fsgid;
      node.endpoint = s;
      r.parent.entries.set(r.name, node);
      s.node = node;
    }
    s.local = {bytes: a.bytes};
    return 0;
  },
  50(fd, backlog) { // listen
    const s = socketOf(this, fd).sock;
    if (!s.connectionWanted) fail(E.OPNOTSUPP);
    if (s.state === 'connected') fail(E.INVAL);
    // A loopback socket not bound yet takes a port of its own; a local one must be named.
    if (!s.local) { if (!s.inet) fail(E.INVAL); bindInet(s, s.family === AF.INET ? ANY4 : ANY6, 0); }
    s.state = 'listening';
    // As Linux: at most somaxconn (4096, or that for a negative one), and one more waits than it says.
    const b = N(backlog);
    s.backlogAsked = b < 0 || b > 4096 ? 4096 : b;
    s.backlogMost = s.backlogAsked + 1;
    s.events++;
    return 0;
  },
  42(fd, address, length) { // connect
    const d = socketOf(this, fd), s = d.sock;
    const a = readAddress(this, s, address, length);
    if (s.netlink) {
      if (!s.local) bindNetlink(this, s, 0, 0);
      s.remote = {portid: a.portid, groups: a.groups};
      return 0;
    }
    if (s.connectionWanted) return connectStream(this, d, s, a);
    if (s.inet) {
      // A datagram socket's peer: the one address it sends to and takes from (AF_UNSPEC: none again).
      if (a.unspec) { s.remote = null; s.state = 'unconnected'; s.events++; return 0; }
      const to = reachable(s, a);
      // Bound, if it was not, at its family's loopback address (a raw socket holds no port).
      if (!s.local && s.type !== SOCK.RAW) bindInet(s, mapped(to.ip) ? LOOPBACK4 : LOOPBACK6, 0);
      s.remote = to;
      s.state = 'connected';
      s.events++;
      return 0;
    }
    const target = namedBy(this, a);
    if (target.type !== s.type) fail(ERR.PROTOTYPE);
    s.peer = target;
    s.remote = target.local;
    s.state = 'connected';
    s.events++;
    return 0;
  },
  43(fd, address, lengthAt) { return accept(this, fd, address, lengthAt, 0n); }, // accept
  288(fd, address, lengthAt, flags) { return accept(this, fd, address, lengthAt, flags); }, // accept4
  44(fd, buf, len, flags, address, length) { // sendto
    const d = socketOf(this, fd);
    return transmit(this, d, this.bytes.subarray(N(buf), N(buf) + N(len)), N(flags), destination(this, d.sock, address, length));
  },
  45(fd, buf, len, flags, address, lengthAt) { // recvfrom
    const d = socketOf(this, fd), f = N(flags);
    // (Where it is to be put is the guest's memory before anything is taken, as recvmsg's.)
    if (N(len) > 0) within(this, N(buf), N(len));
    const r = receive(this, d, this.bytes, N(buf), N(len), f);
    if (!r.peeked) for (const x of r.rights) x.release();
    writeName(this, address, lengthAt, r.from);
    return f & MSG.TRUNC && !d.sock.stream ? r.size : r.n;
  },
  46(fd, msg, flags) { return sendmsg(this, fd, msg, flags); },
  47(fd, msg, flags) { return recvmsg(this, fd, msg, flags); },
  48(fd, how) { // shutdown
    const s = socketOf(this, fd).sock, h = N(how);
    if (h < 0 || h > 2) fail(E.INVAL);
    // A local socket is shut whatever it is connected to, and stays so when it connects (Linux's unix_shutdown
    // asks nothing); a loopback one must be connected.
    if (s.state !== 'connected' && s.family !== AF.UNIX) fail(ERR.NOTCONN);
    if (h !== 1 && !s.shut.rd) { s.shut.rd = true; s.rx.readers--; s.rx.changes++; }
    if (h !== 0 && !s.shut.wr) {
      s.shut.wr = true;
      if (s.peer && s.writes) { s.writes = false; s.peer.rx.writers--; s.peer.rx.changes++; }
      // (a stream that left the machine: whoever holds its far end hears that no more comes)
      s.far?.onwrote?.();
    }
    s.events++;
    return 0;
  },
  51(fd, address, lengthAt) { const s = socketOf(this, fd).sock; writeName(this, address, lengthAt, encode(s, s.local)); return 0; }, // getsockname
  52(fd, address, lengthAt) { // getpeername
    const s = socketOf(this, fd).sock;
    if (s.state !== 'connected') fail(ERR.NOTCONN);
    writeName(this, address, lengthAt, encode(s, s.remote));
    return 0;
  },
  54(fd, level, name, value, length) { // setsockopt
    const s = socketOf(this, fd).sock, l = N(level), n = N(name);
    const on = N(length) >= 4 && this.view.getInt32(N(value), true) !== 0;
    if (l === SOL_SOCKET) {
      if (n === SO.PASSCRED) s.options.passcred = on;
      if (n === SO.REUSEADDR) s.options.reuseaddr = on;
      if (n === SO.REUSEPORT) s.options.reuseport = on;
      // The rest (buffer sizes, SO_KEEPALIVE, SO_LINGER, timeouts) are taken and change nothing here.
      return 0;
    }
    // Netlink's own (NETLINK_EXT_ACK, NETLINK_GET_STRICT_CHK, a group joined): taken, none changes an answer here.
    if (s.netlink) return l === SOL.NETLINK ? 0 : fail(ERR.NOPROTOOPT);
    if (!s.inet) fail(ERR.NOPROTOOPT);
    if (s.type === SOCK.RAW) {
      // The ICMP types a raw socket does not want: ICMP_FILTER's mask, ICMP6_FILTER's 256 bits.
      if (l === SOL.RAW && n === ICMP_FILTER && s.family === AF.INET) { s.filter = N(length) >= 4 ? this.view.getUint32(N(value), true) : 0; return 0; }
      if (l === SOL.ICMPV6 && n === ICMP6_FILTER && s.family === AF.INET6) { s.filter = this.bytes.slice(N(value), N(value) + Math.min(32, N(length))); return 0; }
    }
    // What comes with a datagram: its TTL (IP_RECVTTL), its hop limit (IPV6_RECVHOPLIMIT).
    if (l === SOL.IP && n === IP_RECVTTL) { s.options.recvttl = on; return 0; }
    if (l === SOL.IPV6 && n === IPV6_RECVHOPLIMIT && s.family === AF.INET6) { s.options.recvhops = on; return 0; }
    if (l === IPPROTO.TCP && s.stream) { if (n === TCP_NODELAY) s.options.nodelay = on; return 0; }
    if (l === IPPROTO.IPV6 && s.family === AF.INET6) {
      if (n === IPV6_V6ONLY) { if (s.local) fail(E.INVAL); s.options.v6only = on; }
      return 0;
    }
    if (l === IPPROTO.IP || l === IPPROTO.IPV6 || (l === IPPROTO.UDP && !s.stream)) return 0;
    return fail(ERR.NOPROTOOPT);
  },
  55(fd, level, name, value, lengthAt) { // getsockopt
    const s = socketOf(this, fd).sock, v = this.view, l = N(level), n = N(name);
    const have = v.getUint32(N(lengthAt), true);
    let bytes: Uint8Array;
    const int = (x: number): Uint8Array => { const b = new Uint8Array(4); new DataView(b.buffer).setInt32(0, x, true); return b; };
    if (l === SOL_SOCKET) {
      switch (n) {
        case SO.TYPE: bytes = int(s.type); break;
        case SO.ERROR: bytes = int(s.error); s.error = 0; break;
        case SO.DOMAIN: bytes = int(s.family); break;
        case SO.PROTOCOL: bytes = int(s.protocol); break;
        case SO.ACCEPTCONN: bytes = int(s.state === 'listening' ? 1 : 0); break;
        case SO.PASSCRED: bytes = int(s.options.passcred ? 1 : 0); break;
        case SO.REUSEADDR: bytes = int(s.options.reuseaddr ? 1 : 0); break;
        case SO.REUSEPORT: bytes = int(s.options.reuseport ? 1 : 0); break;
        case SO.SNDBUF: case SO.RCVBUF: bytes = int(s.stream ? STREAM_ROOM : MESSAGE_ROOM); break;
        case SO.PEERCRED: {
          const c = s.peer?.creds, ns = this.cred.ns;
          bytes = new Uint8Array(12);
          const w = new DataView(bytes.buffer);
          w.setInt32(0, c ? nrIn(this.kernel.numbers, this.pidns, c.pid) : 0, true);
          w.setUint32(4, c ? shownIn(ns, c.uid) : -1 >>> 0, true); w.setUint32(8, c ? shownIn(ns, c.gid, true) : -1 >>> 0, true);
          break;
        }
        default: return fail(ERR.NOPROTOOPT);
      }
    } else if (s.inet && l === IPPROTO.TCP && s.stream && n === TCP_NODELAY) bytes = int(s.options.nodelay ? 1 : 0);
    else if (s.family === AF.INET6 && l === IPPROTO.IPV6 && n === IPV6_V6ONLY) bytes = int(s.options.v6only ? 1 : 0);
    else return fail(ERR.NOPROTOOPT);
    this.bytes.set(bytes.subarray(0, Math.min(have, bytes.length)), N(value));
    v.setUint32(N(lengthAt), Math.min(have, bytes.length), true);
    return 0;
  },
};

function mappedStream(p: Proc, fd: bigint): Description & {sock: Endpoint} {
  const d = socketOf(p, fd);
  if (d.sock.family !== AF.UNIX || !d.sock.stream) fail(E.OPNOTSUPP);
  return d;
}

function socketUser(p: Proc): MappedUserMemory {
  const vm = p.memory?.mappedVm;
  if (!vm) throw new Error('Local stream syscall has no mapped address space');
  return vm.userMemory(p);
}

function mappedUnixAddress(user: MappedUserMemory, address: number, size: number): Given {
  if (size < 2 || size > 110) fail(E.INVAL);
  const span = user.copyIn(address, size);
  if (new DataView(span.buffer).getUint16(0, true) !== AF.UNIX) fail(E.INVAL);
  return unixName(span.subarray(2));
}

function mappedMessage(user: MappedUserMemory, at: number): MessageTarget {
  const header = new DataView(user.copyIn(at, 56).buffer);
  const iovAt = Number(header.getBigUint64(16, true)), count = Number(header.getBigUint64(24, true));
  if (count > 1024) fail(E.INVAL);
  const table = new DataView(user.copyIn(iovAt, count * 16).buffer);
  const iov = vectors(table, 0, count, MAPPED_COPY_LIMIT);
  const nameAt = Number(header.getBigUint64(0, true)), control = Number(header.getBigUint64(32, true));
  return {at, iov, nameAt, nameRoom: nameAt ? header.getUint32(8, true) : 0,
    control, room: control ? Number(header.getBigUint64(40, true)) : 0};
}

/** Client entry points for local streams in the inline mapped VM. */
export const MAPPED_NET_CALLS: Calls = {
  41(domain, type, protocol) {
    if (N(domain) !== AF.UNIX) fail(E.AFNOSUPPORT);
    if (kindOf(AF.UNIX, N(type), N(protocol)) !== SOCK.STREAM) fail(E.OPNOTSUPP);
    return install(this, new Endpoint(this.kernel, AF.UNIX, SOCK.STREAM, this), N(type));
  },
  42(fd, address, length) {
    const d = mappedStream(this, fd);
    return connectStream(this, d, d.sock, mappedUnixAddress(socketUser(this), N(address), N(length)));
  },
  46(fd, msg, flags) {
    const d = mappedStream(this, fd), user = socketUser(this);
    const {iov, nameAt, nameRoom, control, room} = mappedMessage(user, N(msg));
    const data = new Uint8Array(iov.reduce((n, [, length]) => n + length, 0));
    let off = 0;
    for (const [address, length] of iov) {
      user.copyInTo(address, data, off, length);
      off += length;
    }
    const rights = room ? controls(this, new DataView(user.copyIn(control, room).buffer), 0, room) : [];
    const target = nameRoom ? mappedUnixAddress(user, nameAt, nameRoom) : null;
    return transmit(this, d, data, N(flags), target, rights);
  },
  47(fd, msg, flags) {
    const d = mappedStream(this, fd), user = socketUser(this), target = mappedMessage(user, N(msg));
    const writable = (at: number, length: number): void => {
      if (user.prefix(at, length, 'write') !== length) fail(E.FAULT);
    };
    const {at, iov, nameAt, nameRoom, control, room} = target;
    if (nameAt) writable(at + 8, 4);
    writable(at + 40, 12);
    for (const [address, length] of iov) writable(address, length);
    writable(nameAt, nameRoom);
    writable(control, room);
    const word = new Uint8Array(8), low = word.subarray(0, 4), view = new DataView(word.buffer);
    return receiveMessage(this, d, N(flags), target, {
      bytes: user.copyOut,
      u32: (address, value) => { view.setUint32(0, value, true); user.copyOut(address, low); },
      u64: (address, value) => { view.setBigUint64(0, value, true); user.copyOut(address, word); },
    });
  },
};
