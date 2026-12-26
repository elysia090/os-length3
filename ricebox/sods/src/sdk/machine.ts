/** A Linux machine: boot, requests, and a saved copy that skips both the
 * boot and the translation. */
import type {EngineExports} from './abi.ts';
import type {Bytes, CompilerInput} from './contracts.ts';
import {compileResident, kindOf, ownedBytes, transfer} from './bytes.ts';
import {attachDevices, type Device} from './devices.ts';
import {live} from './live.ts';
import {attach, residentExports, STOP, type Engine, type SavedTable} from './engine.ts';

export interface LinuxBoot {
  image: Bytes;
  initrd?: Bytes;
  /** Merged EROFS metadata followed by its ordered, immutable data layers. */
  rootfs?: Bytes | readonly Bytes[];
  /** Optional work bound for reaching the rootfs request barrier. */
  bootUnits?: bigint;
  /** Batch uses fixed E820 reservations. Other images follow usable RAM. */
  memoryImage?: {bytes: Bytes; type: 'reserved' | 'pmem' | 'batch'};
  /** Fresh 32-byte bootloader entropy for Linux SETUP_RNG_SEED. */
  rngSeed?: Bytes;
  commandLine?: string;
  /** The machine will be saved and copied: translate sooner what repeats. */
  copies?: boolean;
  ramBytes?: number;
  /** Virtio devices, on the PCI bus in this order. */
  devices?: readonly Device[];
  /** Follow the host's clock from power-on: run it with `live`. */
  realtime?: boolean;
}

/** A rootfs runs to the single request barrier. Raw boots stop at the kernel entry. */
export async function startMachine(compiler: CompilerInput, options: LinuxBoot) {
  const {image, initrd, rootfs, memoryImage, rngSeed} = options;
  const batch = rootfs !== undefined || memoryImage?.type === 'batch';
  if (rootfs !== undefined && (initrd !== undefined || memoryImage !== undefined))
    throw new TypeError('rootfs already supplies the boot image');
  const ramBytes = options.ramBytes ?? (batch ? 32 : 512) * 1024 * 1024;
  // Fixed kernel and mmap placement lets every process of a batch reuse the
  // same compiled code for the same shared libraries.
  const commandLine = options.commandLine ?? (batch
    ? 'root=sods rootfstype=erofs_ram ro init=/init nokaslr norandmaps quiet lpj=3054546 random.trust_bootloader=on panic=-1'
    : '');
  if (!Number.isSafeInteger(ramBytes) || ramBytes < 2097152 ||
      ramBytes > 1073741824 || ramBytes % 4096) throw new RangeError('physical RAM size');
  if (typeof commandLine !== 'string' || commandLine.includes('\0')) throw new RangeError('invalid command line');
  const {devices = [], realtime = false} = options;
  if (batch && (devices.length || realtime)) throw new TypeError('a batch machine has no devices and no real time');
  const copies = options.copies === true;
  if (copies && !batch) throw new TypeError('batch boot required');
  const kernel = ownedBytes(image);
  const disk = initrd === undefined ? new Uint8Array() : ownedBytes(initrd);
  const cmd = new TextEncoder().encode(commandLine);
  const parts = rootfs === undefined ? (memoryImage ? [ownedBytes(memoryImage.bytes)] : [])
    : (Array.isArray(rootfs) ? rootfs : [rootfs]).map(ownedBytes);
  const type = rootfs === undefined ? memoryImage?.type : 'batch';
  const kind = type === 'reserved' ? 2 : type === 'pmem' ? 12 : type === 'batch' ? 3 : 0;
  const extraSize = parts.reduce((n, part) => n + part.length, 0);
  if ((extraSize && !kind) || parts.some(part => part.length % 4096) || (batch && !extraSize)
      || ramBytes + extraSize > 1073741824) throw new RangeError('invalid physical image');
  const seed = rngSeed === undefined ? (batch ? globalThis.crypto.getRandomValues(new Uint8Array(32))
    : new Uint8Array()) : ownedBytes(rngSeed);
  if (seed.length && seed.length !== 32) throw new RangeError('Linux boot seed size');
  const length = kernel.length + disk.length + extraSize + seed.length + cmd.length;
  if (length > 128 * 1024 * 1024) throw new RangeError('boot input capacity');
  // Capture bytes before the first asynchronous boundary.
  const bytes = new Uint8Array(length);
  let at = 0;
  for (const part of [kernel, disk, ...parts, seed, cmd]) {
    bytes.set(part, at);
    at += part.length;
  }
  const kernelSize = kernel.length, diskSize = disk.length, seedSize = seed.length;
  const module = await compileResident(compiler);
  const e = residentExports(module, () => { throw new Error('unexpected process write from guest CPU'); });
  if (!e.sods_linux || !e.sods_mode || !e.sods_physical || !e.sods_instruction_byte ||
      !e.sods_transmit || !e.sods_receive) throw new TypeError('machine ABI unavailable');
  if ((extraSize || seedSize) && !e.sods_linux_boot) throw new TypeError('extended boot ABI unavailable');
  transfer(e, bytes);
  const loaded = e.sods_linux_boot
    ? e.sods_linux_boot(kernelSize, diskSize, ramBytes, extraSize, kind, seedSize)
    : e.sods_linux(kernelSize, diskSize, ramBytes);
  if (loaded !== 1) throw new RangeError('invalid Linux boot layout');
  if (batch && (!e.sods_batch || !e.sods_batch_ready || !e.sods_batch_output || !e.sods_abandon_batch))
    throw new TypeError('batch ABI unavailable');
  if (copies) {
    if (!e.sods_batch_copies) throw new TypeError('batch ABI unavailable');
    e.sods_batch_copies();
  }
  const cpu = control(e, attach(e, {}), buildOf(module), {batch: type === 'batch', ramBytes, extraSize, realtime}, devices, false);
  // The rootfs API pays for Linux startup only once. The low-level boot
  // contract remains unfunded, including explicit E820 images.
  if (rootfs !== undefined) {
    await cpu.untilHalt(options.bootUnits);
    if (!e.sods_batch_ready!()) throw new Error('Linux halted before the batch barrier');
  }
  return cpu;
}

interface Shape { batch: boolean; ramBytes: number; extraSize: number; realtime: boolean }
/** The operations of a machine whose engine already holds its state. */
function control(e: EngineExports, cpu: Engine, build: string, shape: Shape, devices: readonly Device[], resumed: boolean) {
  const {batch, ramBytes, extraSize} = shape;
  let wake = () => {};
  const serve = attachDevices(e, devices, resumed, () => wake());
  const clock = shape.realtime ? live(e, cpu, serve) : null;
  if (clock) wake = clock.wake;
  // `argv` is absent for a prepared machine, `input` while preparing one.
  function submit(argv: readonly string[] | undefined, input: Uint8Array | undefined) {
    if (!batch || !e.sods_batch) throw new TypeError('batch boot required');
    if (argv && (!argv.length || !argv[0] || argv.length > 256 || argv.some(a => typeof a !== 'string' || a.includes('\0'))))
      throw new RangeError('invalid argv');
    if (input && kindOf.call(input) !== 'Uint8Array') throw new TypeError('expected bytes');
    const args = new TextEncoder().encode(argv ? argv.join('\0') + '\0' : ''), data = input ?? new Uint8Array();
    if (args.length > 3840 || data.length > 4096) throw new RangeError('batch capacity');
    if (!input && !e.sods_batch_prepare) throw new TypeError('preparation unavailable');
    const request = new Uint8Array(32 + args.length + data.length);
    globalThis.crypto.getRandomValues(request.subarray(0, 32));
    request.set(args, 32);
    request.set(data, 32 + args.length);
    transfer(e, request);
    const pages = input ? e.sods_batch(args.length) : e.sods_batch_prepare!(args.length);
    if (pages < 0) throw new Error('not at a batch boundary');
    return pages;
  }
  const submitBatch = (argv: readonly string[], input: Uint8Array = new Uint8Array()) => submit(argv, input);
  async function untilHalt(limit?: bigint) {
    const end = limit === undefined ? undefined : cpu.work().units + limit;
    for (;;) {
      const remaining = end === undefined ? 2_000_000n : end - cpu.work().units;
      if (remaining <= 0n) throw new RangeError('batch work limit');
      const stop = cpu.run(remaining >= 2_000_000n ? 2_000_000 : Number(remaining));
      if (stop.code === STOP.halt) return;
      if (stop.code === STOP.compile) await cpu.compilePending();
      else if (stop.code !== STOP.budget) throw new Error(`Linux stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  }
  let executing = false;
  async function request<T>(argv: readonly string[] | undefined, input: Uint8Array | undefined,
      maxUnits: bigint | undefined, finish: (restoredPages: number) => T) {
    if (!batch || !e.sods_batch_output) throw new TypeError('batch boot required');
    if (executing) throw new Error('a batch is already running');
    if (maxUnits !== undefined && (typeof maxUnits !== 'bigint' || maxUnits <= 0n))
      throw new RangeError('batch work limit');
    executing = true;
    let submitted = false;
    try {
      const restoredPages = submit(argv, input);
      submitted = true;
      await untilHalt(maxUnits);
      return finish(restoredPages);
    } catch (err) {
      // A trap ends the engine. Another call would only hide the cause.
      if (submitted && !(err instanceof WebAssembly.RuntimeError)) e.sods_abandon_batch!();
      throw err;
    } finally { executing = false; }
  }
  function output(restoredPages: number) {
    const p = e.sods_batch_output!() >>> 0;
    if (!p) throw new Error('invalid or truncated batch result');
    const view = new DataView(e.memory.buffer, p, 5);
    const n = view.getUint16(1, true), m = view.getUint16(3, true);
    if (n > 4096 || m > 4096) throw new RangeError('batch result length');
    const data = new Uint8Array(e.memory.buffer, p + 5, n + m);
    return {exit: view.getUint8(0), stdout: data.slice(0,n), stderr: data.slice(n), restoredPages};
  }
  /** Replay the prepared Linux image with fresh inputs and entropy. The optional
   * work limit covers this request, including repeated instruction elements. */
  function runBatch(argv: readonly string[], input: Uint8Array = new Uint8Array(), maxUnits?: bigint) {
    return request(argv, input, maxUnits, output);
  }
  /** Run one command up to its first look at stdin and stay there. From
   * then on the machine only takes `runInput`. A command that ends without
   * reading is refused, and the machine still takes `runBatch`. */
  function prepare(argv: readonly string[], maxUnits?: bigint) {
    return request(argv, undefined, maxUnits, () => {
      if (!e.sods_batch_ready!()) throw new Error('the command ended without reading its input');
    });
  }
  /** Finish the prepared command with this stdin. Every call starts from the same point. */
  function runInput(input: Uint8Array = new Uint8Array(), maxUnits?: bigint) {
    return request(undefined, input, maxUnits, output);
  }
  return Object.freeze({
    context: cpu.context, work: cpu.work, run: cpu.run, compilePending: cpu.compilePending,
    discard: cpu.discard, mode: e.sods_mode, linkResolutions: cpu.linkResolutions,
    submitBatch, runBatch, prepare, runInput, untilHalt, resources: cpu.resources,
    /** Serve the requests the guest announced: due after a stop with `STOP.device`. */
    serve,
    /** Run in real time, for a machine started with `realtime`. */
    live: clock?.run,
    /** Copy the machine between two runs. The last request's memory is
     * rolled back first, so the copy holds the state every request starts
     * from and what translation has learned. Starts this machine has not found
     * worth translating begin their count anew, here and in every copy. */
    save() {
      if (executing) throw new Error('a batch is running');
      e.sods_batch_settle?.();
      return save(e, cpu, build, shape);
    },
    /** Drain one byte from COM1, or from COM2 as line 1. An empty queue has no byte. */
    transmit(line: 0 | 1 = 0) {
      const byte = e.sods_transmit!(line);
      return byte < 0 ? undefined : byte;
    },
    /** A full receive buffer refuses the byte without overwriting guest data. */
    receive(byte: number, line: 0 | 1 = 0) {
      if (!Number.isInteger(byte) || byte < 0 || byte > 255) throw new RangeError('serial byte');
      const taken = e.sods_receive!(byte, line) === 1;
      if (taken) wake();
      return taken;
    },
    /** Up to 15 executable bytes at the current PC, without a guest fetch. */
    instructionBytes() {
      const bytes: number[] = [];
      for (let i = 0; i < 15; i++) {
        const value = e.sods_instruction_byte!(i);
        if (value < 0) break;
        bytes.push(value);
      }
      return Uint8Array.from(bytes);
    },
    physical8(address: bigint) {
      if (typeof address !== 'bigint' || address < 0n || (address >= BigInt(batch ? ramBytes : ramBytes + extraSize)
          && !(batch && ((address >= 0x40000000n && address < 0x40000000n + BigInt(extraSize))
            || (address >= 0x80000000n && address < 0x80004000n)))))
        throw new RangeError('physical address');
      const value = e.sods_physical!(address);
      if (value < 0) throw new RangeError('physical RAM unavailable');
      return value;
    },
  });
}

/** `state` belongs to one compiler build. `code` is an ordinary module, so
 * a host that caches compiled modules by URL keeps it compiled. Both run
 * with the authority of the compiler: take them from the same source. */
export interface SavedMachine { state: Bytes; code: Bytes }

const MAGIC = 0x31564153; // "SAV1"
const PAGE = 4096;
interface Header { build: string; bytes: number; table: SavedTable; shape: Shape; runs: [number, number][] }

function buildOf(module: WebAssembly.Module) {
  const [id] = WebAssembly.Module.customSections(module, 'sods.build');
  return id ? new TextDecoder().decode(id) : '';
}

// The engine keeps its whole state in linear memory, and its stack is
// empty between runs. Only the function table lives outside.
function save(e: EngineExports, cpu: Engine, build: string, shape: Shape): SavedMachine {
  if (!build) throw new TypeError('this compiler has no build identity');
  const {table, code} = cpu.saveCode();
  const memory = new Uint8Array(e.memory.buffer), words = new BigUint64Array(e.memory.buffer);
  const runs: [number, number][] = [];
  let count = 0;
  for (let page = 0; page < memory.length / PAGE; page++) {
    let at = page * PAGE / 8;
    const end = at + PAGE / 8;
    while (at < end && words[at] === 0n) at++;
    if (at === end) continue;
    count++;
    const last = runs.at(-1);
    if (last && last[0] + last[1] === page) last[1]++;
    else runs.push([page, 1]);
  }
  const header = new TextEncoder().encode(JSON.stringify({build, bytes: memory.length, table, shape, runs} satisfies Header));
  const state = new Uint8Array(8 + header.length + count * PAGE);
  new DataView(state.buffer).setUint32(0, MAGIC, true);
  new DataView(state.buffer).setUint32(4, header.length, true);
  state.set(header, 8);
  let at = 8 + header.length;
  for (const [page, n] of runs) {
    state.set(memory.subarray(page * PAGE, (page + n) * PAGE), at);
    at += n * PAGE;
  }
  return {state, code};
}

/** Continue a saved machine without its boot or its translations. */
export async function resumeMachine(compiler: CompilerInput, saved: {state: Bytes; code: CompilerInput},
    devices: readonly Device[] = []) {
  const state = ownedBytes(saved.state);
  const view = new DataView(state.buffer, state.byteOffset, state.length);
  if (state.length < 8 || view.getUint32(0, true) !== MAGIC) throw new TypeError('expected a saved machine');
  const data = 8 + view.getUint32(4, true);
  const {build, bytes, table, shape, runs} = JSON.parse(new TextDecoder().decode(state.subarray(8, data))) as Header;
  // Kept to save this machine again. A compiled module has no bytes to read.
  const bodies = saved.code instanceof WebAssembly.Module ? undefined : ownedBytes(saved.code).slice() as Bytes;
  const [module, code] = await Promise.all([compileResident(compiler), compileResident(bodies ?? saved.code)]);
  if (buildOf(module) !== build) throw new TypeError('the machine was saved by another compiler build');
  if (runs.reduce((n, run) => n + run[1], 0) * PAGE !== state.length - data) throw new RangeError('truncated saved machine');
  const e = residentExports(module, () => { throw new Error('unexpected process write from guest CPU'); });
  // A page that was zero may hold initial data in a new instance.
  new Uint8Array(e.memory.buffer).fill(0);
  e.memory.grow((bytes - e.memory.buffer.byteLength) / 65536);
  const memory = new Uint8Array(e.memory.buffer);
  let at = data;
  for (const [page, n] of runs) {
    memory.set(state.subarray(at, at += n * PAGE), page * PAGE);
  }
  return control(e, attach(e, {saved: {...table, module: code, code: bodies}}), build, shape, devices, true);
}
