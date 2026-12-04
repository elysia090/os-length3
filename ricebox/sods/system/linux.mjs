// Direct x86-64 Linux boot. No translated userspace kernel, host syscall
// forwarding or device selection by platform. This release uses its own
// unchanged C CPU/MMU table owner and the matching C Wasm emitter.
import {openArtifact} from './artifact.mjs';
import {runMachine} from './execution/machine-runtime.mjs';
import {BlockDevice} from './execution/block-device.mjs';
import {waitForClock} from './execution/idle-clock.mjs';

export async function runLinux(releaseUrl, releaseSha256, {
  signal, disk, onConsole = () => {}, readConsoleByte, shouldClose = () => false,
} = {}) {
  if (readConsoleByte !== undefined && typeof readConsoleByte !== 'function')
    throw new TypeError('Console input must be an explicit byte source');
  const block = disk === undefined ? undefined : new BlockDevice(disk);
  let artifact;
  try {
    artifact = await openArtifact(releaseUrl, releaseSha256, signal);
    const m = artifact.manifest, o = m.objects;
    if (block && BigInt(m.ramBytes) > block.address) throw new RangeError('block MMIO overlaps guest RAM');
    // The boot header must be authentic BEFORE either Wasm module is loaded.
    // Later immutable boot extents authenticate on demand; disk is a separate lease.
    const header = await artifact.read('kernel', 0, 4096);
    const [vm, compiler] = await Promise.all(['vm', 'compiler'].map(name => artifact.read(name, 0, o[name].bytes)));
    signal?.throwIfAborted();
    const encoder = new TextEncoder();
    const bootstrap = new Map([
      ['boot.header', header],
      ['boot.command', encoder.encode(m.command)],
      ['boot.json', encoder.encode(JSON.stringify({
        imageBytes: o.kernel.bytes, initramfsBytes: o.initramfs.bytes, ramBytes: m.ramBytes,
      }))],
    ]);
    const read = name => {
      if (!bootstrap.has(name)) throw new Error('Undeclared Sods bootstrap input');
      return bootstrap.get(name);
    };
    const readExtent = (kind, at, length) => artifact.read(
      ({2: 'kernel', 3: 'initramfs', 5: 'system'})[kind], at, length);
    return await runMachine(read, vm, compiler, readExtent, {
      extended: true, keepAlive: true, warmCuts: 64,
      block, generation: block?.generation,
      immutableImage: o.system ? {address: '0x30000000', bytes: o.system.bytes} : undefined,
      bootEntropy: crypto.getRandomValues(new Uint8Array(64)),
      idleWait: event => waitForClock({...event, signal}),
      // A byte remains at the source until the C UART accepts it.
      onConsole, readInput: readConsoleByte, shouldClose: () => Boolean(signal?.aborted) || shouldClose(),
    });
  } finally {
    artifact?.close();
    await block?.close();
  }
}
