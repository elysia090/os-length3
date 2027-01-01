/** Linked regions packed into one module.
 *
 * Rust gives every linked region the same types and imports, puts the same
 * link, page lookup and string functions behind it, and marks the module with an
 * empty `sods.linked.v1` section. Only the regions move, and they never
 * name their own indices. The link can tail-call itself at its fixed
 * index even when regions from different modules share the helpers. */
type Bytes = Uint8Array<ArrayBuffer>;
export interface LinkedBody { readonly hints?: Bytes; readonly code: Bytes; readonly link: Bytes; readonly lookup?: Bytes; readonly strings?: Bytes }
export interface LinkedImports {
  memory: WebAssembly.Memory; table: WebAssembly.Table;
  target: Function; read: Function; stack: Function; effect: Function;
}

const bodies = new WeakMap<WebAssembly.Module, LinkedBody>();
export function rememberLinked(module: WebAssembly.Module, body: LinkedBody) { bodies.set(module, body); }
export function linkedBody(module: WebAssembly.Module) { return bodies.get(module); }

/** A region without links numbers its imports its own way, so it stays a module by itself. */
const ALONE = 'sods.alone.v1';
const whole = new WeakMap<WebAssembly.Module, Bytes>();
export function rememberAlone(module: WebAssembly.Module, bytes: Bytes) { whole.set(module, bytes.slice()); }
export function aloneBytes(module: WebAssembly.Module) { return whole.get(module); }
/** The modules `linkedModule` carried along. */
export function carriedAlone(module: WebAssembly.Module): Bytes[] {
  return WebAssembly.Module.customSections(module, ALONE).map(bytes => new Uint8Array(bytes));
}

/** Reads a module from `at` on. */
function reader(bytes: Uint8Array, at: number) {
  const number = () => {
    let value = 0;
    for (let shift = 0; ; shift += 7) {
      const byte = bytes[at++]!;
      value |= (byte & 127) << shift;
      if (byte < 128) return value >>> 0;
    }
  };
  return {number, get at() { return at; }, set at(value) { at = value; },
    take: (size: number) => bytes.slice(at, at += size) as Bytes};
}

/** The body of a linked region, copied out of its module. */
export function readLinked(bytes: Uint8Array): LinkedBody | undefined {
  const r = reader(bytes, 8), {number, take} = r;
  let linked = false, hints: Uint8Array | undefined;
  while (r.at < bytes.length) {
    const id = bytes[r.at++], length = number(), end = r.at + length;
    if (id === 0) {
      const size = number(), name = String.fromCharCode(...bytes.subarray(r.at, r.at += size));
      if (name === 'sods.linked.v1') linked = true;
      else if (name === 'metadata.code.branch_hint') {
        number(); number(); // one function, the region itself
        hints = bytes.subarray(r.at, end);
      }
    } else if (id === 10) {
      if (!linked) return;
      const [code, link, lookup, strings] = Array.from({length: number()}, () => take(number()));
      return {code: code!, link: link!, ...(hints && {hints: hints.slice() as Bytes}), ...(lookup && {lookup}), ...(strings && {strings})};
    }
    r.at = end;
  }
}

/** The bodies `linkedModule` put into this module, in their order. */
export function unpackLinked(bytes: Uint8Array): LinkedBody[] {
  const r = reader(bytes, 8), {number, take} = r;
  const hints = new Map<number, Bytes>();
  while (r.at < bytes.length) {
    const id = bytes[r.at++], length = number(), end = r.at + length;
    if (id === 0) {
      const name = String.fromCharCode(...take(number()));
      if (name === 'metadata.code.branch_hint') for (let n = number(); n; n--) {
        const index = number(), from = r.at;
        for (let k = number(); k; k--) { number(); take(number()); }
        hints.set(index, bytes.slice(from, r.at) as Bytes);
      }
    } else if (id === 10) {
      const [first, link, lookup, strings, ...rest] = Array.from({length: number()}, () => take(number()));
      const shared = {link: link!, ...(lookup!.length > unused.length && {lookup: lookup!}),
        ...(strings!.length > unused.length && {strings: strings!})};
      return [first!, ...rest].map((code, i) => {
        const hint = hints.get(place(i));
        return {code, ...shared, ...(hint && {hints: hint})};
      });
    }
    r.at = end;
  }
  return [];
}

const u = (value: number) => {
  const out: number[] = [];
  do { out.push(value & 127 | (value > 127 ? 128 : 0)); value >>>= 7; } while (value);
  return out;
};
const text = (s: string) => [...u(s.length), ...Array.from(s, c => c.charCodeAt(0))];
const I32 = 0x7f, I64 = 0x7e;
const type = (...params: number[]) => [0x60, ...u(params.length), ...params, 1, I32];
// The region, the read, stack and effect imports, the link, the page lookup, the strings.
const types = [type(I32, I32), type(I32, I64, I32, I32), type(I32, I64, I64),
  type(I32, I32, I64, I64, I64),
  type(I32, I32, I32, I32, I64), type(I32, I64, I32, I32, I32),
  type(I32, I32, I32, I64, I64, I64, I64, I64)];
const engine = text('engine');
const imports = [
  [...text('memory'), 2, 0, 0], [...text('read'), 0, 1], [...text('stack'), 0, 2],
  [...text('effect'), 0, 3], [...text('target'), 0, 0], [...text('table'), 1, 0x70, 0, 0],
].flatMap(entry => [...engine, ...entry]);
// Four imported functions, one region, the three shared ones, more regions.
const place = (i: number) => i ? 7 + i : 4;
// `unreachable` where no region calls a shared function.
const unused = [0, 0, 0x0b];

/** One instance holding every body; the result keeps their order. */
export function packLinked(list: readonly LinkedBody[], owner: LinkedImports): Function[] {
  return placeLinked(new WebAssembly.Module(linkedModule(list)), list.length, owner);
}
export function placeLinked(module: WebAssembly.Module, count: number, owner: LinkedImports): Function[] {
  const {exports} = new WebAssembly.Instance(module, {engine: {...owner}});
  return Array.from({length: count}, (_, i) => exports['r' + i] as Function);
}

/** The module `placeLinked` accepts, with `alone` carried in it. It names nothing of its engine. */
export function linkedModule(list: readonly LinkedBody[], alone: readonly Bytes[] = []): Bytes {
  const parts: ArrayLike<number>[] = [[0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]];
  const section = (id: number, content: ArrayLike<number>[]) => {
    parts.push([id, ...u(content.reduce((n, part) => n + part.length, 0))], ...content);
  };
  for (const module of alone) section(0, [text(ALONE), module]);
  if (!list.length) return joined(parts);
  const shared = (name: 'lookup' | 'strings') => list.find(body => body[name])?.[name] ?? unused;
  section(1, [u(types.length), ...types]);
  section(2, [u(6), imports]);
  section(3, [u(list.length + 3), [0, 4, 5, 6], new Uint8Array(list.length - 1)]);
  section(7, [u(list.length), ...list.map((_, i) => [...text('r' + i), 0, ...u(place(i))])]);
  const hinted = list.flatMap((body, i) => body.hints ? [u(place(i)), body.hints] : []);
  section(0, [text('metadata.code.branch_hint'), u(hinted.length / 2), ...hinted]);
  const [first, ...rest] = list.map(body => body.code);
  const code = [first!, list[0]!.link, shared('lookup'), shared('strings'), ...rest].map(body => [u(body.length), body]);
  section(10, [u(code.length), ...code.flat()]);
  return joined(parts);
}
function joined(parts: readonly ArrayLike<number>[]): Bytes {
  const bytes = new Uint8Array(parts.reduce((n, part) => n + part.length, 0));
  let at = 0;
  for (const part of parts) { bytes.set(part, at); at += part.length; }
  return bytes;
}
