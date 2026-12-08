// A caller pins the release; transport/cache cannot nominate a guest.
import {decodeManifest, isReleasePin, releaseChunkBytes as chunkSize, releaseObjects} from './release.mjs';

async function sha256(bytes) {
  const hash = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, '0')).join('');
}

async function readExact(response, size) {
  if (!response.ok || !response.body) throw new Error('Sods artifact unavailable');
  const reader = response.body.getReader(), bytes = new Uint8Array(size);
  let at = 0;
  try {
    for (;;) {
      const {value, done} = await reader.read();
      if (done) break;
      if (value.length > size - at) throw new Error('Oversized Sods artifact');
      bytes.set(value, at);
      at += value.length;
    }
  } finally {
    try { await reader.cancel(); } finally { reader.releaseLock(); }
  }
  if (at !== size) throw new Error('Truncated Sods artifact');
  return bytes;
}

export async function openArtifact(url, pin, signal) {
  if (!isReleasePin(pin))
    throw new Error('Pinned Sods guest SHA-256 required');
  const manifestUrl = new URL(url);
  if (!['https:', 'http:'].includes(manifestUrl.protocol) || manifestUrl.username ||
      manifestUrl.password || manifestUrl.hash || manifestUrl.search)
    throw new Error('Sods release URL must be an explicit HTTP(S) resource');
  const reply = await fetch(manifestUrl, {signal, redirect: 'error', cache: 'no-cache'});
  const size = Number(reply.headers.get('Content-Length'));
  if (!reply.ok || !Number.isSafeInteger(size) || size < 1 || size > 1048576) {
    await reply.body?.cancel();
    throw new Error('Sized Sods release manifest required');
  }
  const bytes = await readExact(reply, size);
  if (await sha256(bytes) !== pin) throw new Error('Sods release identity mismatch');
  const manifest = decodeManifest(bytes);
  const cache = new Map(), pending = new Map();
  let closed = false;
  async function fetchChunk(name, index) {
    const object = manifest.objects[name], offset = index * chunkSize;
    const count = Math.min(chunkSize, object.bytes - offset), end = offset + count - 1;
    const response = await fetch(new URL(object.file, manifestUrl), {
      signal, redirect: 'error', cache: 'no-store',
      headers: {Range: 'bytes=' + offset + '-' + end},
    });
    if (response.status !== 206 ||
        response.headers.get('Content-Range') !== 'bytes ' + offset + '-' + end + '/' + object.bytes) {
      await response.body?.cancel();
      throw new Error('Exact Sods extent unavailable: ' + name);
    }
    const content = await readExact(response, count);
    if (await sha256(content) !== object.chunks[index])
      throw new Error('Sods extent identity mismatch: ' + name);
    return content;
  }
  function chunk(name, index) {
    const key = name + ':' + index;
    const cached = cache.get(key);
    if (cached) {
      cache.delete(key);
      cache.set(key, cached);
      return cached;
    }
    const active = pending.get(key);
    if (active) return active;
    const request = fetchChunk(name, index).then(content => {
      if (!closed) {
        while (cache.size >= 4) cache.delete(cache.keys().next().value);
        cache.set(key, content);
      }
      return content;
    }).finally(() => pending.delete(key));
    pending.set(key, request);
    return request;
  }
  function checkOpen() {
    if (closed) throw new Error('Sods artifact closed');
    signal?.throwIfAborted();
  }
  return {manifest, async read(name, offset, size) {
    checkOpen();
    const object = releaseObjects.includes(name) && manifest.objects[name];
    if (!object || !Number.isSafeInteger(offset) || offset < 0 ||
        !Number.isSafeInteger(size) || size < 1 || offset > object.bytes - size)
      throw new Error('Sods artifact extent outside authority');
    const output = new Uint8Array(size);
    // At most two in flight per read. Initial VM and compiler loads run
    // concurrently (four ranges total); an ordinary one-page demand still
    // reads only its containing chunk. Every chunk is authenticated first.
    const first = Math.floor(offset / chunkSize);
    const last = Math.floor((offset + size - 1) / chunkSize);
    for (let index = first; index <= last; index += 2) {
      const pair = index < last
        ? await Promise.all([chunk(name, index), chunk(name, index + 1)])
        : [await chunk(name, index)];
      checkOpen();
      for (const [delta, part] of pair.entries()) {
        const partOffset = (index + delta) * chunkSize;
        const start = Math.max(offset, partOffset);
        const end = Math.min(offset + size, partOffset + part.length);
        output.set(part.subarray(start - partOffset, end - partOffset), start - offset);
      }
    }
    return output;
  }, close() { closed = true; cache.clear(); }};
}
