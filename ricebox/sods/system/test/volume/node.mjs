import {open} from 'node:fs/promises';
import {witness} from './witness.mjs';

const [base, pin, phase, path, mode] = process.argv.slice(2);
if (mode !== undefined && (mode !== 'fail-flush' || phase !== 'write'))
  throw new Error('Invalid test mode');
const fault = mode === 'fail-flush' ? {armed: false, failed: 0} : undefined;
let file = await open(path, 'r+');
const stats = {read: 0, write: 0, flush: 0};
try {
  const volume = {
    bytes: (await file.stat()).size,
    async read(at, count) {
      const data = new Uint8Array(count);
      for (let i = 0; i < count;) {
        const {bytesRead: n} = await file.read(data, i, count - i, at + i);
        if (!n) throw new Error('Short volume read');
        i += n;
      }
      ++stats.read;
      return data;
    },
    async write(at, data) {
      for (let i = 0; i < data.length;) {
        const {bytesWritten: n} = await file.write(data, i, data.length - i, at + i);
        if (!n) throw new Error('Short volume write');
        i += n;
      }
      ++stats.write;
    },
    async flush() {
      if (fault?.armed) {
        ++fault.failed;
        throw new Error('Injected failure before physical flush');
      }
      await file.sync();
      ++stats.flush;
    },
    async close() { await file.close(); file = undefined; },
  };
  const result = await witness(base, pin, phase, volume, stats,
    fault ? 103n : phase === 'write' ? 101n : 102n,
    line => console.error((mode ?? phase) + ': ' + line), fault);
  console.log(JSON.stringify({host: 'Node process', ...result,
    ...(fault ? {failedFlushes: fault.failed} : {})}));
} finally {
  await file?.close();
}
