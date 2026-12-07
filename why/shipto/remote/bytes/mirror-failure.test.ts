import assert from 'node:assert/strict';
import fs from 'node:fs';
import {createHash} from 'node:crypto';
import {syncBuiltinESMExports} from 'node:module';
import {dirname, join} from 'node:path';
import {Writable} from 'node:stream';
import {test} from 'node:test';
import {mirror, type Pinned} from './mirror.ts';

for (const failure of ['ENOSPC', 'EIO', 'close']) {
  test(`mirror catches ${failure}, cancels the body, continues remaining pins and removes temporary files`, async () => {
    const bytes = new Uint8Array(100_000).fill(7);
    const pins: Pinned[] = ['bad', 'good'].map(file => ({key: file, path: `/${file}`, tag: 'test', file,
      sha256: createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length,
      type: 'application/octet-stream', url: `https://test/${file}`}));
    const original = fs.createWriteStream;
    const files: string[] = [], put: string[] = [];
    let cancelled = false;
    fs.createWriteStream = ((path, options) => {
      files.push(String(path));
      if (files.length > 1) return original(path, options);
      return new Writable({write(_chunk, _encoding, callback) {
        if (failure === 'close') this.destroy();
        else callback(Object.assign(new Error(failure), {code: failure}));
      }});
    }) as typeof fs.createWriteStream;
    syncBuiltinESMExports();
    try {
      await assert.rejects(mirror(pins, {
        async has() { return false; },
        async put(p, file) { assert.deepEqual(new Uint8Array(fs.readFileSync(file)), bytes); put.push(p.key); },
      }, {api: '', repo: '', fetch: async url => String(url).endsWith('/bad')
        ? new Response(new ReadableStream({start(c) { c.enqueue(bytes); }, cancel() { cancelled = true; }}))
        : new Response(bytes)}, () => {}), failure === 'close' ? /premature close/i : new RegExp(failure));
      assert.deepEqual(put, ['good']);
      assert.equal(cancelled, true);
      assert.equal(files.length, 2);
      assert.equal(fs.existsSync(dirname(files[0])), false);
    } finally {
      fs.createWriteStream = original;
      syncBuiltinESMExports();
    }
  });
}

test('a failed pin frees its partial file before the next pin needs that disk space', async () => {
  const capacity = 4096;
  const data = [Buffer.alloc(100_000, 1), Buffer.alloc(capacity, 2)];
  const pins: Pinned[] = data.map((bytes, i) => {
    const key = i === 0 ? 'bad' : 'good';
    return {key, path: `/${key}`, tag: 'test', file: key, bytes: bytes.length,
      sha256: createHash('sha256').update(bytes).digest('hex'), type: 'application/octet-stream', url: `https://test/${key}`};
  });
  const full = Object.assign(new Error('ENOSPC: staging is full'), {code: 'ENOSPC'});
  const original = fs.createWriteStream;
  const files: string[] = [], put: string[] = [];
  let wroteBytes = 0, nextUsed = -1, closed = false, closedAtNext = false, cancelled = false;
  fs.createWriteStream = ((path, options) => {
    files.push(String(path));
    if (files.length !== 1) {
      closedAtNext = closed;
      const directory = dirname(String(path));
      nextUsed = fs.readdirSync(directory).reduce((n, entry) => n + fs.statSync(join(directory, entry)).size, 0);
      if (nextUsed + data[1].byteLength > capacity) return new Writable({
        write(_chunk, _encoding, callback) { callback(full); },
      });
      return original(path, options);
    }
    // The first stream leaves a real file at capacity before the next write reports ENOSPC.
    const output = original(path, {fs: {open: fs.open, close: fs.close,
      write(fd: number, buffer: Buffer, offset: number, length: number, position: number | null,
        callback: (error: NodeJS.ErrnoException | null, bytesWritten: number, buffer: Buffer) => void) {
        const available = Math.min(length, capacity - wroteBytes);
        if (available === 0) {
          queueMicrotask(() => callback(full, 0, buffer));
          return;
        }
        fs.write(fd, buffer, offset, available, position, (error, written, result) => {
          wroteBytes += written;
          callback(error, written, result);
        });
      },
    }});
    output.once('close', () => { closed = true; });
    return output;
  }) as typeof fs.createWriteStream;
  syncBuiltinESMExports();
  try {
    await assert.rejects(mirror(pins, {
      async has() { return false; },
      async put(p, file) { assert.deepEqual(fs.readFileSync(file), data[1]); put.push(p.key); },
    }, {api: '', repo: '', fetch: async url => String(url).endsWith('/bad')
      ? new Response(new ReadableStream({start(c) { c.enqueue(data[0]); }, cancel() { cancelled = true; }}))
      : new Response(data[1])}, () => {}), /^Error: release files not on the Remote:\n  bad: ENOSPC: staging is full$/);
    assert.equal(wroteBytes, capacity);
    assert.equal(closedAtNext, true);
    assert.equal(cancelled, true);
    assert.equal(nextUsed, 0);
    assert.notEqual(files[0], files[1]);
    assert.deepEqual(put, ['good']);
    assert.equal(fs.existsSync(dirname(files[0])), false);
  } finally {
    fs.createWriteStream = original;
    syncBuiltinESMExports();
  }
});

for (const removalFails of [false, true]) {
  test(removalFails ? 'a staging removal error does not erase the original pin failure or stop the next pin'
    : 'a refused upload removes its checked file before the next pin starts', async () => {
    const pins: Pinned[] = ['bad', 'good'].map(file => ({key: file, path: `/${file}`, tag: 'test', file, bytes: file.length,
      sha256: createHash('sha256').update(file).digest('hex'), type: 'application/octet-stream', url: `https://test/${file}`}));
    const put: string[] = [];
    let staged: string | undefined;
    const remove = fs.rmSync;
    if (removalFails) {
      fs.rmSync = (path, options) => {
        if (String(path) === staged) throw new Error('EIO: cannot unlink staged file');
        remove(path, options);
      };
      syncBuiltinESMExports();
    }
    try {
      await assert.rejects(mirror(pins, {
        async has() { return false; },
        async put(p, file) {
          assert.equal(fs.readFileSync(file, 'utf8'), p.key);
          if (p.key === 'bad') {
            staged = file;
            throw new Error('bucket refused the checked upload');
          }
          put.push(p.key);
        },
      }, {api: '', repo: '', fetch: async url => new Response(new URL(String(url)).pathname.slice(1))}, () => {},
      async p => {
        if (p.key === 'good') {
          assert.ok(staged);
          assert.equal(fs.existsSync(staged), removalFails);
        }
      }), {message: 'release files not on the Remote:\n  bad: bucket refused the checked upload' +
        (removalFails ? '\n  bad: removing staged file: EIO: cannot unlink staged file' : '')});
      assert.deepEqual(put, ['good']);
      assert.ok(staged);
      assert.equal(fs.existsSync(dirname(staged)), false);
    } finally {
      if (removalFails) {
        fs.rmSync = remove;
        syncBuiltinESMExports();
      }
    }
  });
}
