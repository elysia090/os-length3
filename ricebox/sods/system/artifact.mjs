// A caller pins the release; transport/cache cannot nominate a guest.
const chunkSize = 65536;
const objects = ['kernel', 'initramfs', 'system', 'vm', 'compiler'];
const hashPattern = /^[a-f0-9]{64}$/;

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

export function decodeManifest(bytes) {
  const m = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes));
  if (!m || m.format !== 'linux-release-v1' || m.cpu !== 'x86-64-v2' ||
      !Number.isSafeInteger(m.ramBytes) || m.ramBytes < 67108864 ||
      m.ramBytes > 1073741824 || m.ramBytes % 4096 ||
      typeof m.command !== 'string' || m.command.includes('\0') ||
      new TextEncoder().encode(m.command).length > 3000)
    throw new Error('Unsupported Sods guest profile');
  for (const name of objects) {
    const o = m.objects?.[name];
    if (name === "system" && o === null) continue; // Initramfs-only machine.
    if (!o || o.file !== name + '.object' || !Number.isSafeInteger(o.bytes) ||
        o.bytes < (name === 'kernel' ? 4096 : 1) || o.bytes > 268435456 ||
        o.chunkBytes !== chunkSize || typeof o.sha256 !== 'string' || !hashPattern.test(o.sha256) ||
        !Array.isArray(o.chunks) || o.chunks.length !== Math.ceil(o.bytes / chunkSize) ||
        !o.chunks.every(h => typeof h === 'string' && hashPattern.test(h)))
      throw new Error('Invalid Sods artifact descriptor: ' + name);
  }
  return m;
}

export async function openArtifact(url, pin, signal) {
  if (typeof pin !== 'string' || !hashPattern.test(pin))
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
  const cache = new Map();
  async function chunk(name, index) {
    const key = name + ':' + index;
    const cached = cache.get(key);
    if (cached) {
      cache.delete(key);
      cache.set(key, cached);
      return cached;
    }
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
    while (cache.size >= 4) cache.delete(cache.keys().next().value);
    cache.set(key, content);
    return content;
  }
  return {manifest, async read(name, offset, size) {
    signal?.throwIfAborted();
    const object = objects.includes(name) && manifest.objects[name];
    if (!object || !Number.isSafeInteger(offset) || offset < 0 ||
        !Number.isSafeInteger(size) || size < 1 || offset > object.bytes - size)
      throw new Error('Sods artifact extent outside authority');
    const output = new Uint8Array(size);
    for (let got = 0; got < size;) {
      const at = offset + got, part = await chunk(name, Math.floor(at / chunkSize));
      const within = at % chunkSize, count = Math.min(size - got, part.length - within);
      output.set(part.subarray(within, within + count), got);
      got += count;
    }
    return output;
  }, close() { cache.clear(); }};
}
