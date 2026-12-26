// Off-thread integrity checks and Cache Storage writes for the page. Returned
// bytes travel back by transfer; the page decides which assets are retained.
import {checkAsset, type AssetRequest} from './check-assets.ts';

addEventListener('message', async ({data}: MessageEvent<AssetRequest & {id: number}>) => {
  const {id} = data;
  if ('keep' in data) {
    const {url, cache, bytes} = data.keep, size = bytes.length;
    try {
      await (await caches.open(cache)).put(url,
        new Response(bytes as BlobPart, {headers: {'content-type': 'application/octet-stream', 'content-length': String(size)}}));
      postMessage({id, size});
    } catch (error) { postMessage({id, error: String(error)}); }
    return;
  }
  const lent = data.bytes;
  try {
    const {bytes, sha256} = await checkAsset(new Uint8Array(lent), data.unpack), buffer = bytes.buffer as ArrayBuffer;
    postMessage({id, bytes: buffer, sha256}, {transfer: [buffer]});
  } catch (error) { postMessage({id, error: String(error), bytes: lent}, {transfer: lent.byteLength ? [lent] : []}); }
});
