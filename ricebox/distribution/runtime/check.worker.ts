// Off-thread integrity checks and Cache Storage writes for the page. Returned
// bytes travel back by transfer; the page decides which assets are retained.
import {checkAsset, checkPublishedAot, RejectedPublishedAot, storedParts, type AssetRequest, type AssetStore} from './check-assets.ts';

async function keep({id, keep: k}: AssetStore & {id: number}) {
  try {
    const out = await storedParts(k.parts, k.seal);
    const c = await caches.open(k.cache);
    await c.put(k.url, new Response(out as BlobPart, {headers: {'content-type': 'application/octet-stream', 'content-length': String(out.length)}}));
    postMessage({id, size: out.length});
  } catch (err) {
    postMessage({id, error: String(err)});
  }
}

addEventListener('message', async (e: MessageEvent<AssetRequest & {id: number}>) => {
  if ('keep' in e.data) { void keep(e.data); return; }
  if ('published' in e.data) {
    const {id, bytes: lent, published} = e.data;
    try {
      const {sha256, image} = await checkPublishedAot(new Uint8Array(lent), published);
      const result = image && {wasm: image.wasm.buffer, segments: image.segments};
      const transfer = result ? [lent, result.wasm, ...(result.segments ?? []).map(segment => segment.bytes.buffer)] : [lent];
      postMessage({id, bytes: lent, sha256, published: result}, {transfer});
    } catch (err) {
      postMessage({id, error: String(err), rejected: err instanceof RejectedPublishedAot, bytes: lent}, {transfer: [lent]});
    }
    return;
  }
  const {id, bytes: lent, unpack, prepare} = e.data;
  try {
    const checked = await checkAsset(new Uint8Array(lent), unpack, prepare);
    // A check starts with a transferred ArrayBuffer and returns owned bytes.
    const bytes = checked.bytes.buffer as ArrayBuffer;
    const transfer = [bytes, ...(checked.segments ?? []).map(segment => segment.bytes.buffer)];
    postMessage({id, ...checked, bytes}, {transfer});
  } catch (err) {
    postMessage({id, error: String(err), bytes: lent}, {transfer: lent.byteLength ? [lent] : []});
  }
});
