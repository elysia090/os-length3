// Byte verification and cache sealing are the same in the page and its Worker.
import {prepareImage} from './prepare-image.ts';
import type {Segment} from '../format/wasm-image.ts';
import {digest} from './download.ts';

export type AssetCheck = {bytes: ArrayBuffer; unpack: boolean; prepare?: {shared: boolean}};
export type AssetStore = {keep: {url: string; cache: string; parts: Uint8Array[]; seal: boolean}};
/** A monolithic release asset, bound by the stored digest in the authenticated index. */
export interface PublishedAotDescriptor { sha256: string; size: number; expanded: number; shared: boolean }
export type PublishedAotCheck = { bytes: ArrayBuffer; published: PublishedAotDescriptor };
export interface PublishedImage { wasm: Uint8Array<ArrayBuffer>; segments: Segment[] | null }
export class RejectedPublishedAot extends Error {}
export interface PublishedAotResult { bytes: Uint8Array; sha256: string; image: PublishedImage | null }
export type AssetRequest = AssetCheck | AssetStore | PublishedAotCheck;
export type AssetReply = {bytes?: ArrayBuffer; sha256?: string; size?: number; segments?: Segment[] | null; published?: {wasm: ArrayBuffer; segments: Segment[] | null} | null; rejected?: boolean; error?: string};

export interface CheckedAsset {
  bytes: Uint8Array;
  sha256: string;
  size?: number;
  segments?: Segment[] | null;
}

async function inflate(bytes: Uint8Array) {
  return new Uint8Array(await new Response(new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer());
}

export async function checkAsset(bytes: Uint8Array, unpack: boolean, translated?: {shared: boolean}): Promise<CheckedAsset> {
  const body = unpack ? await inflate(bytes) : bytes;
  const sha256 = await digest(body);
  if (!translated) return {bytes: body, sha256};
  const result = prepareImage(body, translated);
  return {bytes: result.wasm, sha256, size: body.byteLength, segments: result.segments};
}

/** Reject stored corruption before inflation. SHA of the deterministic expanded
 * bytes adds no authority here: this descriptor names the stored bytes, not a
 * second digest over the same code. Return those original bytes for the cache. */
export async function checkPublishedAot(bytes: Uint8Array, asset: PublishedAotDescriptor): Promise<PublishedAotResult> {
  if (bytes.byteLength !== asset.size) return {bytes, sha256: '', image: null};
  const sha256 = await digest(bytes);
  if (sha256 !== asset.sha256) return {bytes, sha256, image: null};
  try {
    const body = await inflate(bytes);
    if (body.byteLength !== asset.expanded) throw new Error('published Wasm decoded size disagrees with its index');
    return {bytes, sha256, image: prepareImage(body, {shared: asset.shared})};
  } catch (cause) { throw new RejectedPublishedAot(String(cause), {cause}); }
}

export async function storedParts(parts: readonly Uint8Array[], seal: boolean): Promise<Uint8Array> {
  if (parts.length === 1 && !seal) return parts[0]!;
  const size = parts.reduce((n, part) => n + part.byteLength, 0);
  const out = new Uint8Array(size + (seal ? 32 : 0));
  let at = 0;
  for (const part of parts) { out.set(part, at); at += part.byteLength; }
  if (seal) out.set(new Uint8Array(await crypto.subtle.digest('SHA-256', out.subarray(0, size))), size);
  return out;
}
