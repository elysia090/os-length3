// A packed file's bytes: fetched when they are first wanted, and used only once they are what the pack's table says
// (../../format/pack.ts), whose digest names the pack.
import {LINE, checkFileDigest, checkTableDigest, entriesOf} from '../../format/pack.ts';
import type {Packed} from '../../format/mount.ts';

export interface Ranged { status: number; bytes: Uint8Array }
export type ReadRange = (url: string, at: number, length: number) => Promise<Ranged>;
export type Digest = (bytes: Uint8Array) => Promise<Uint8Array>;
/** Reads one file of the packs whole, checked and expanded. */
export type ReadMember = (file: Packed['files'][number]) => Promise<Uint8Array>;

/** A read that failed on its way is a file error to the program that asked, so it is asked again first, this long
 * after each failure. An answer that would be the same again is not. */
const AGAIN = [200, 1000, 3000];
const passing = (status: number) => status === 408 || status === 429 || status >= 500;

/** A pack no larger than this comes whole with its first file: its other files are likely wanted next. */
const WHOLE = 128 << 10;

export function packReader(index: Packed, base: string, {range, digest, decode, again = AGAIN}: {
  range: ReadRange; digest: Digest; decode(stored: Uint8Array, size: number): Uint8Array; again?: readonly number[];
}): ReadMember {
  const entries = entriesOf(index);
  /** Bytes [at, at+length) of a pack, also from a server that ignores ranges. */
  async function part(pack: Packed['packs'][number], at: number, length: number): Promise<Uint8Array> {
    const url = new URL(`packs/${pack.name}`, base).href;
    for (let failed = 0;; failed++) {
      const last = failed === again.length;
      try {
        const {status, bytes} = await range(url, at, length);
        const whole = status === 200, answered = whole || status === 206;
        if (answered && bytes.length === (whole ? pack.bytes : length)) return whole ? bytes.subarray(at, at + length) : bytes;
        const wrong = new Error(answered ? 'root: wrong pack response length' : `root: ${url} answered ${status}`);
        if (last || !answered && !passing(status)) return Promise.reject(wrong);
      } catch (error) { if (last) throw error; }
      await new Promise(resolve => setTimeout(resolve, again[failed]));
    }
  }
  const once = <T>(make: (number: number) => Promise<T>) => {
    const made = new Map<number, Promise<T>>();
    return (number: number) => {
      let value = made.get(number);
      if (!value) {
        made.set(number, value = make(number));
        value.catch(() => { made.delete(number); }); // the next reader asks again
      }
      return value;
    };
  };
  const whole = once(number => part(index.packs[number]!, 0, index.packs[number]!.bytes));
  const table = once(async number => {
    const pack = index.packs[number]!, length = entries[number]!.size * LINE;
    const bytes = pack.bytes <= WHOLE ? (await whole(number)).subarray(0, length) : await part(pack, 0, length);
    checkTableDigest(await digest(bytes), pack.name);
    return bytes;
  });
  return async file => {
    if (!file.len) return new Uint8Array(0);
    const pack = index.packs[file.pack], entry = entries[file.pack]?.get(file.at);
    if (!pack || entry?.len !== file.len) throw new Error('root: a file outside its pack');
    const [lines, stored] = await Promise.all([table(file.pack), pack.bytes <= WHOLE
      ? whole(file.pack).then(bytes => bytes.subarray(file.at, file.at + file.len)) : part(pack, file.at, file.len)]);
    checkFileDigest(await digest(stored), lines, entry.line, pack.name);
    return file.raw ? stored.slice() : decode(stored, file.size);
  };
}
