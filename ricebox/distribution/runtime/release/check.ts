// What the page and its checking Worker say to each other, and the check itself: the same in both.
import {digest} from './download.ts';

export type AssetRequest = {bytes: ArrayBuffer; unpack: boolean} | {keep: {url: string; cache: string; bytes: Uint8Array}};
export type AssetReply = {bytes?: ArrayBuffer; sha256?: string; size?: number; error?: string};

/** The digest of `bytes`, unpacked first when asked. */
export async function checkAsset(bytes: Uint8Array, unpack: boolean): Promise<{bytes: Uint8Array; sha256: string}> {
  const body = unpack
    ? new Uint8Array(await new Response(new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer())
    : bytes;
  return {bytes: body, sha256: await digest(body)};
}
