import {bytes, witness} from './witness.mjs';

self.onmessage = async ({data: {phase, name, pin, seedPin}}) => {
  let access;
  try {
    const root = await navigator.storage.getDirectory();
    const exists = await root.getFileHandle(name).catch(error => {
      if (error.name !== 'NotFoundError') throw error;
      return undefined;
    });
    if (Boolean(exists) !== (phase === 'read')) throw new Error('Expected explicit OPFS create or reopen');
    const file = exists ?? await root.getFileHandle(name, {create: true});
    access = await file.createSyncAccessHandle();
    if (phase === 'write') {
      const response = await fetch('/seed');
      if (!response.ok) throw new Error('Missing seed');
      const seed = new Uint8Array(await response.arrayBuffer());
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', seed)),
        b => b.toString(16).padStart(2, '0')).join('');
      if (digest !== seedPin || seed.length !== bytes) throw new Error('Unexpected seed');
      if (access.write(seed, {at: 0}) !== seed.length) throw new Error('Short seed');
      access.flush();
    }
    const stats = {read: 0, write: 0, flush: 0};
    const volume = {
      bytes: access.getSize(),
      read(at, count) {
        const data = new Uint8Array(count);
        if (access.read(data, {at}) !== count) throw new Error('Short OPFS block read');
        ++stats.read;
        return data;
      },
      write(at, data) {
        if (access.write(data, {at}) !== data.length) throw new Error('Short OPFS block write');
        ++stats.write;
      },
      flush() { access.flush(); ++stats.flush; },
      close() { access.close(); access = undefined; },
    };
    const result = await witness(location.origin, pin, phase, volume, stats,
      phase === 'write' ? 201n : 202n, line => self.postMessage({line}));
    self.postMessage({result});
  } catch (error) {
    self.postMessage({error: String(error.stack ?? error)});
  } finally {
    access?.close();
  }
};
