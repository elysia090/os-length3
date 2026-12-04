// Direct x86-64 Linux boot. No translated userspace kernel, host syscall
// forwarding or device selection by platform. This release uses its own
// unchanged C CPU/MMU table owner and the matching C Wasm emitter.
import {openArtifact} from './artifact.mjs';
import {runMachine} from './execution/machine-runtime.mjs';
import {blockAddress, BlockDevice} from './execution/block-device.mjs';
import {waitForClock} from './execution/idle-clock.mjs';

export async function runLinux(releaseUrl, releaseSha256, {
  signal, disk, controlPort, onConsole = () => {}, readConsoleByte, beforeConsoleByte,
  onBootAssets, shouldClose = () => false,
} = {}) {
  if (onBootAssets !== undefined && typeof onBootAssets !== 'function')
    throw new TypeError('Boot asset observation must be callable');
  if (readConsoleByte !== undefined && typeof readConsoleByte !== 'function')
    throw new TypeError('Console input must be an explicit byte source');
  if (beforeConsoleByte !== undefined && typeof beforeConsoleByte !== 'function')
    throw new TypeError('Console capacity must be an explicit source');
  if (controlPort !== undefined && (typeof controlPort?.read !== 'function' ||
      typeof controlPort?.write !== 'function'))
    throw new TypeError('Control UART needs its own byte source and sink');
  if (disk !== undefined && typeof disk !== 'function')
    throw new TypeError('Block authority must be lent after boot authentication');
  let artifact, block;
  try {
    artifact = await openArtifact(releaseUrl, releaseSha256, signal);
    const m = artifact.manifest, o = m.objects;
    if (disk && BigInt(m.ramBytes) > blockAddress) throw new RangeError('block MMIO overlaps guest RAM');
    // The boot header must be authentic BEFORE either Wasm module is loaded.
    // Later immutable boot extents authenticate on demand; disk is a separate lease.
    const header = await artifact.read('kernel', 0, 4096);
    const [vm, compiler] = await Promise.all(['vm', 'compiler'].map(name => artifact.read(name, 0, o[name].bytes)));
    signal?.throwIfAborted();
    if (disk) {
      // Prove the release and its initial executable material before asking
      // the sole caller to open any writable storage.
      const lease = await disk();
      try { block = new BlockDevice(lease); }
      catch (error) { await lease?.volume?.close?.(); throw error; }
      signal?.throwIfAborted();
    }
    onBootAssets?.();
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
      block, controlPort, generation: block?.generation,
      immutableImage: o.system ? {address: '0x30000000', bytes: o.system.bytes} : undefined,
      bootEntropy: crypto.getRandomValues(new Uint8Array(64)),
      idleWait: event => waitForClock({...event, signal}),
      // A byte remains at the source until the C UART accepts it.
      onConsole, readInput: readConsoleByte, beforeConsoleByte,
      shouldClose: () => Boolean(signal?.aborted) || shouldClose(),
    });
  } finally {
    artifact?.close();
    await block?.close();
  }
}
