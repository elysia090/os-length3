/** What a page and Node both offer to a runtime of ricebox. Nothing of the guest runs here. */
export async function sha256(bytes: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  // SubtleCrypto accepts ordinary backed input, not SharedArrayBuffer.
  const input = bytes.buffer instanceof ArrayBuffer ? bytes as Uint8Array<ArrayBuffer> : Uint8Array.from(bytes);
  return new Uint8Array(await globalThis.crypto.subtle.digest('SHA-256', input));
}

interface RangeResponse { status: number; bytes: Uint8Array<ArrayBuffer> }
function rangeHeader(offset: number, length: number): string {
  const end = offset + length;
  if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(length) || !Number.isSafeInteger(end) || offset < 0 || length <= 0)
    throw new RangeError('expected a nonempty byte range');
  return 'bytes=' + offset + '-' + (end - 1);
}
/** No byte for `quiet` milliseconds is a failure, not a wait. */
export async function range(url: string, offset: number, length: number, quiet = 10_000): Promise<RangeResponse> {
  const headers = {Range: rangeHeader(offset, length)}, stop = new AbortController();
  const stalled = () => stop.abort(new Error(`${url}: nothing came for ${quiet} ms`));
  let timer = setTimeout(stalled, quiet);
  try {
    const response = await fetch(url, {headers, signal: stop.signal});
    const parts: Uint8Array[] = [];
    let got = 0;
    if (response.body) for (const reader = response.body.getReader();;) {
      const {done, value} = await reader.read();
      if (done) break;
      clearTimeout(timer);
      timer = setTimeout(stalled, quiet);
      parts.push(value);
      got += value.length;
    }
    const bytes = new Uint8Array(got);
    got = 0;
    for (const part of parts) { bytes.set(part, got); got += part.length; }
    return {status: response.status, bytes};
  } finally { clearTimeout(timer); }
}
