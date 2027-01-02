// Run the signed installer or a prepared direct-boot image. Only the guest writes
// serial bytes. A budget checkpoint is never proof that /init ran.
import assert from 'node:assert/strict';
import {createHash, randomBytes} from 'node:crypto';
import {appendFileSync} from 'node:fs';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setImmediate} from 'node:timers/promises';
import {once} from 'node:events';
import {startMachine} from '../../src/index.mjs';

const folder = process.argv[2];
if (!folder) throw new Error('supply the verified Debian installer input directory');
const pin = JSON.parse(await readFile(new URL('pin.json', import.meta.url)));
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
async function load(name, identity = pin.sources[name]) {
  const bytes = await readFile(join(folder, name));
  const [size, digest] = identity;
  if (bytes.length !== size || sha256(bytes) !== digest) throw new Error(`wrong Debian ${name} input`);
  return bytes;
}

const direct = process.argv[4] === '--direct';
const profile = direct ? JSON.parse(process.argv[5]) : pin;
const image = direct ? await load('vmlinux', profile.kernel) : await load('linux');
const initrd = direct ? undefined : await load('initrd.gz');
const memoryImage = direct ? {type: profile.type, bytes: await load('rootfs.img', profile.rootfs)} : undefined;
const compiler = await readFile(process.env.SODS_WASM || new URL('../../compiler.wasm', import.meta.url));
const module = await WebAssembly.compile(compiler);
const b = pin.board;
const ramBytes = direct ? profile.ramBytes : b.frames * b.page;
const options = {image, initrd, memoryImage, commandLine: profile.commandLine, ramBytes};
if (direct) options.rngSeed = randomBytes(32);
const stdio = process.argv[3] === '--stdio';
const limit = Number(process.env.SODS_BOOT_UNITS ?? (stdio ? 50000000000 : 2500000));
assert(Number.isSafeInteger(limit) && limit >= 2500000, 'supply at least 2500000 work units');
const hex = n => '0x' + n.toString(16);
const serial = [];
const trace = process.env.SODS_BOOT_TRACE;
const report = {
  compiler: sha256(compiler), kernel: sha256(image), initrd: initrd ? sha256(initrd) : null,
  limit, checkpoints: [], booted: false,
};
const cpu = await startMachine(module, options);
const read = (addr, n) => Buffer.from(Array.from({length: n}, (_, i) => cpu.physical8(BigInt(addr + i))));
const field = offset => read(b.zeroPage + offset, 4).readUInt32LE();
const entry = direct ? Number(image.readBigUInt64LE(24)) : b.entry;
assert.equal(cpu.context().pc, BigInt(entry));
assert.equal(cpu.context().gpr[6], BigInt(b.zeroPage));
assert.equal(field(0x214), entry);
assert.equal(field(0x218), direct ? 0 : b.initrdAt);
assert.equal(field(0x21c), initrd?.length ?? 0);
assert.equal(field(0x228), b.commandLineAt);
const ranges = direct ? [
  ...b.memoryMap.slice(0,2), [1 << 20, ramBytes - (1 << 20), 1],
  [ramBytes, memoryImage.bytes.length, profile.type === 'pmem' ? 12 : 2],
] : b.memoryMap;
assert.equal(read(b.zeroPage + 0x1e8, 1)[0], ranges.length);
for (const [i, range] of ranges.entries()) {
  const row = read(b.zeroPage + 0x2d0 + 20 * i, 20);
  assert.deepEqual([Number(row.readBigUInt64LE()), Number(row.readBigUInt64LE(8)), row.readUInt32LE(16)], range);
}
assert.equal(read(b.gdt + 16, 8).readBigUInt64LE(), direct ? 0x00af9b000000ffffn : 0x00cf9b000000ffffn);
assert.equal(read(b.commandLineAt, profile.commandLine.length + 1).toString(), profile.commandLine + '\0');
const samples = direct ? [[ramBytes, memoryImage.bytes]] : [
  [b.entry, image.subarray(b.protectedFileOffset, b.protectedFileOffset + b.protectedBytes)],
  [b.initrdAt, initrd],
];
for (const [at, bytes] of samples) {
  for (const i of [0, bytes.length >> 1, bytes.length - 32]) assert.deepEqual(read(at+i,32), bytes.subarray(i,i+32));
}
assert.equal(cpu.work().units, 0n);

// Feed only the observed CPU. The second launch compares grant boundaries
// without touching the host terminal. Leave a rejected byte queued for retry.
let pending = Buffer.alloc(0);
async function advance(machine, end) {
  const terminal = stdio && machine === cpu;
  let stop;
  do {
    const before = Number(machine.work().units);
    if (terminal) {
      await setImmediate();
      if (!pending.length) pending = process.stdin.read() ?? pending;
      while (pending.length && machine.receive(pending[0])) pending = pending.subarray(1);
    }
    const grant = Math.min(end - before, terminal && pending.length ? 50000 : 2000000);
    stop = machine.run(grant);
    const after = Number(machine.work().units);
    assert(after >= before && after <= before + grant);
    const offset = serial.length;
    for (let byte; (byte = machine.transmit()) !== undefined;) serial.push(byte);
    // Optional host-side measurements. Record before releasing UART bytes
    // so even a successful external observer can stop us immediately.
    if (trace && machine === cpu && (offset !== serial.length || after === end ||
        Math.floor(after / 20000000) !== Math.floor(before / 20000000) || (stop.code && stop.code !== 6))) {
      const {pc, rflags} = machine.context();
      const row = {ms: Math.round(performance.now() - started), pc: hex(pc), flags: hex(rflags),
        serialEnd: serial.length, code: stop.code, ...machine.work()};
      appendFileSync(trace, JSON.stringify(row, (_, x) => typeof x === 'bigint' ? String(x) : x) + '\n');
    }
    if (terminal && offset < serial.length && !process.stdout.write(Buffer.from(serial.slice(offset))))
      await once(process.stdout, 'drain');
    if (stop.code === 6) {
      await machine.compilePending();
      assert.equal(Number(machine.work().units), after);
    } else if (terminal && stop.code === 13 && (machine.context().rflags & 512n)) {
      // Interruptible HLT without a scheduled timer. The next RX edge can
      // wake this CPU. Never spin on a refused byte or advance its clock.
      if (pending.length || process.stdin.readableEnded) return stop;
      if (!process.stdin.readableLength) await once(process.stdin, 'readable');
    } else if (stop.code !== 0) return stop;
    else assert.equal(after, before + grant);
  } while (Number(machine.work().units) < end);
  return stop;
}

const started = performance.now();
const checkpoints = direct ? [0, 1, limit] : [0, 1, 51, 52, 18626, 18627, 2500000, 810010095, 845000000, 890000000, 1010000000, 1100000000, 1400000000, 1800000000, limit];
for (const end of new Set(checkpoints.filter(n => n <= limit))) {
  const stop = await advance(cpu, end);
  const {units, retired, regionBuilds} = cpu.work();
  const {pc, rflags} = cpu.context();
  if (process.env.SODS_BOOT_PROGRESS) console.error(String(units), hex(pc), serial.length, 'serial bytes');
  report.checkpoints.push({units, retired, mode: cpu.mode(), pc: hex(pc), flags: hex(rflags), regionBuilds, code: stop.code});
  if (stop.code !== 0) {
    report.stop = {...stop, pc: hex(pc), fault: hex(stop.fault),
      instruction: Buffer.from(cpu.instructionBytes()).toString('hex'), gpr: cpu.context().gpr.map(hex)};
    process.exitCode = 1;
    break;
  }
  assert.equal(cpu.mode(), !direct && end < 18627 ? 32 : 64);
  if (direct) continue;
  if (end === 1) assert.equal(pc, BigInt(b.entry + 1));
  if (end === 51) assert.equal(pc, 0x1b5ef09n);
  if (end === 52) assert.equal(pc, 0x1b5ef0bn);
  if (end === 18627) {
    assert.equal(pc, 0x1000200n);
    const other = await startMachine(module, options);
    try {
      assert.equal((await advance(other, end)).code, 0);
      assert.deepEqual(other.context(), cpu.context());
      assert.equal(other.work().retired, retired);
      assert.equal(other.mode(), cpu.mode());
    } finally { other.discard(); }
  }
}
report.elapsedMs = Math.round(performance.now() - started);
report.work = cpu.work();
report.serialSHA256 = sha256(Buffer.from(serial));
report.serial = Buffer.from(serial).toString('latin1');
cpu.discard();
const encode = value => JSON.stringify(value, (_, x) => typeof x === 'bigint' ? String(x) : x, 2);
if (stdio) {
  process.stdin.destroy();
  console.error(encode(report.stop ?? {budgetExhausted: report.work.units}));
  process.exitCode = 1; // Only the serial observer can witness a successful shell.
} else console.log(encode(report));
if (direct) {
  assert.equal(report.initrd, null);
} else if (report.work.units >= 845000000n) {
  assert(report.serial.includes('Linux version ' + pin.kernelVersion + ' '));
  assert(report.serial.includes('Command line: ' + pin.commandLine + '\r\n'));
  assert(report.serial.includes('printk: legacy bootconsole [uart8250] enabled'));
  assert(report.serial.includes('tsc: Detected 305.454 MHz TSC'));
  assert(!report.serial.includes('Fast TSC calibration using PIT'));
}
if (!direct && report.work.units >= 1010000000n) {
  assert(report.serial.includes('legacy console [ttyS0] enabled'));
  assert(report.serial.includes('x86/fpu: x87 FPU will use FXSAVE'));
}
if (!direct && report.work.units >= 1100000000n) assert(report.serial.includes('devtmpfs: initialized'));
if (!direct && report.work.units >= 1400000000n) assert(report.serial.includes('Trying to unpack rootfs image as initramfs'));
if (!direct && report.work.units >= 1800000000n) assert(report.serial.includes('clocksource: Switched to clocksource tsc'));
