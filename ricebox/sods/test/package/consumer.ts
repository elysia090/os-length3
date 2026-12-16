// The package supplies all runtime code. Only this fixture is staged next to it.
import assert from 'node:assert/strict';
import {once} from 'node:events';
import {readFileSync} from 'node:fs';
import {isMainThread, parentPort, Worker, workerData} from 'node:worker_threads';
import {createElfRunner, createFixedImageCompiler, createImageCompiler, runImage} from 'sods';
import {
  openMapped, openUserspace, startUserspace,
  type MappedSpace, type MappedStop, type UserStop,
} from 'sods/userspace';
import {writeTicket} from 'sods/write-ticket';

type Compiler = Uint8Array | WebAssembly.Module;
type Streams = [Buffer[], Buffer[]];
type Write = (fd: number, bytes: Uint8Array) => number;
type Receipt = {status: number; stdout: string; stderr: string};
type Payload = {file: string; compiler: WebAssembly.Module};

function capture(streams: Streams): Write {
  return (fd, bytes) => {
    assert(fd === 1 || fd === 2);
    streams[fd - 1].push(Buffer.from(bytes));
    return bytes.length;
  };
}

function receipt(status: number, [stdout, stderr]: Streams): Receipt {
  return {status, stdout: Buffer.concat(stdout).toString('hex'), stderr: Buffer.concat(stderr).toString('hex')};
}

async function runOwned(launch: (write: Write) => Promise<number>): Promise<Receipt> {
  const streams: Streams = [[], []];
  return receipt(await launch(capture(streams)), streams);
}

async function serve(initial: UserStop | MappedStop): Promise<Receipt> {
  const streams: Streams = [[], []];
  const write = capture(streams);
  let stop = initial;
  for (;;) {
    switch (stop.kind) {
      case 'need-code':
        stop = await stop.resume();
        continue;
      case 'timeslice':
        stop = stop.resume();
        continue;
      case 'exit':
        return receipt(stop.status, streams);
    }
    const [fd, address, length] = stop.args;
    if (stop.number === 60n) stop = stop.exit(Number(fd & 255n));
    else if (stop.number === 1n && (fd === 1n || fd === 2n)) {
      write(Number(fd), stop.memory.copyIn(address, Number(length)));
      stop = stop.resume(length);
    } else throw new Error('unexpected installed guest syscall');
  }
}

type Load = {
  at: bigint; end: bigint; flags: number; bytes: Uint8Array;
  window(generation: object, pc: bigint, max: number): Uint8Array;
};

async function runMapped(compiler: Compiler, elf: Uint8Array): Promise<Receipt> {
  const cpu = await openMapped(compiler);
  const header = new DataView(elf.buffer, elf.byteOffset, elf.byteLength);
  const u16 = (offset: number) => header.getUint16(offset, true);
  const u32 = (offset: number) => header.getUint32(offset, true);
  const u64 = (offset: number) => header.getBigUint64(offset, true);
  const entry = u64(24), ph = Number(u64(32)), loads: Load[] = [];
  for (let i = 0; i < u16(56); i++) {
    const p = ph + i * u16(54);
    if (u32(p) !== 1) continue;
    const at = u64(p + 16), off = Number(u64(p + 8)), size = Number(u64(p + 32));
    const bytes = elf.subarray(off, off + size);
    loads.push({
      at, end: at + u64(p + 40), flags: u32(p + 4), bytes,
      window(_generation, pc, max) {
        const start = Number(pc - at);
        return Uint8Array.from(bytes.subarray(start, start + max));
      },
    });
  }
  const page = 65_536;
  const stackBase = Math.ceil(Math.max(...loads.map(load => Number(load.end))) / page) * page;
  const stack = BigInt(stackBase + page);
  const memory = new WebAssembly.Memory({initial: stackBase / page + 1});
  const ram = new Uint8Array(memory.buffer);
  for (const part of loads) ram.set(part.bytes, Number(part.at));
  const permits: MappedSpace['permits'] = (pc, length, mode) =>
    (pc >= BigInt(stackBase) && pc + length <= stack) ||
    loads.some(load => pc >= load.at && pc + length <= load.end && !!(load.flags & (mode === 'read' ? 4 : 2)));
  const space: MappedSpace = {
    generation: {}, memory, permits,
    find: pc => loads.find(load => (load.flags & 1) && pc >= load.at && pc < load.at + BigInt(load.bytes.length)),
    beginRead: (pc, length) => permits(pc, length, 'read'),
    beginWrite: (pc, length) => permits(pc, length, 'write'),
  };
  return serve(cpu(space, {entry, stack}));
}

const ticket = writeTicket(), peer = writeTicket(ticket.buffer);
assert(peer.reply(3));
assert.equal(ticket.wait(), 3);
assert.equal(ticket.cancel(), false);

const received = workerData as Payload | null;
const file = isMainThread ? process.argv[2] : received?.file;
assert(file);
const compilerBytes = readFileSync(new URL(import.meta.resolve('sods/compiler.wasm')));
const compilerModule = isMainThread ? await WebAssembly.compile(compilerBytes) : received?.compiler;
assert(compilerModule instanceof WebAssembly.Module);
const elf = readFileSync(file);
const input = {argv: ['guest']};
const previous = process.env.SODS_PREVIOUS_COMPILER;
if (previous) {
  const wrong = readFileSync(previous);
  for (const compiler of [wrong, new WebAssembly.Module(wrong)])
    await assert.rejects(openMapped(compiler), /Incompatible Sods mapped compiler: missing function export "mappedProof"/);
}

const imageFromBytes = (await createImageCompiler(compilerBytes))(elf);
const imageFromModule = (await createImageCompiler(compilerModule))(elf);
const fixed = (await createFixedImageCompiler(compilerBytes))(elf);
const runElf = await createElfRunner(compilerBytes);
const result = {
  imageBytes: await runOwned(write => runImage(imageFromBytes, write, input)),
  imageModule: await runOwned(write => runImage(imageFromModule, write, input)),
  fixed: await runOwned(write => runImage(fixed, write, input)),
  direct: await runOwned(write => runElf(elf, write, input)),
  externalBytes: await serve(await startUserspace((await openUserspace(compilerBytes))(elf), input)),
  externalModule: await serve(await startUserspace((await openUserspace(compilerModule))(elf), input)),
  mappedBytes: await runMapped(compilerBytes, elf),
  mappedModule: await runMapped(compilerModule, elf),
  imageUnits: imageFromBytes.work.units,
};

if (isMainThread) {
  const worker = new Worker(new URL(import.meta.url), {workerData: {file, compiler: compilerModule} satisfies Payload});
  const finished = once(worker, 'exit');
  const [remote] = await once(worker, 'message');
  assert.equal((await finished)[0], 0, 'installed Worker did not exit cleanly');
  console.log(JSON.stringify([result, remote]));
} else {
  assert(parentPort);
  parentPort.postMessage(result);
  parentPort.close();
}
