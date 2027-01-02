// One static executable of a release run as it is, by the release's own compiler: no machine is started, and its
// system calls are those of the files its caller holds. The release's index says its mode, links and stored bytes.
import {openUserspace, startUserspace, type ProcessInput} from '../../../sods/src/sdk/userspace.ts';
import {readMachine} from '../../format/machine.ts';
import {readReleaseIndex, releaseIndexAsset, type About, type Index, type StoredBlob} from '../../format/manifest.ts';
import {LINE, checkFileDigest, checkTableDigest, entriesOf} from '../../format/pack.ts';
import {checkAsset} from '../release/check.ts';
import {digest} from '../release/download.ts';
import {openDecoder} from '../release/pack-codec.ts';
import {E, Refused, type FdTable} from './files.ts';
import {runProgram} from './process.ts';
export {Description, FdTable, File, O} from './files.ts';

export interface PackedFileRequest {
  about: Pick<About, 'index' | 'sha256' | 'version'>;
  /** The index `about` names. */
  index: Uint8Array;
  /** What `machine.json` says, for a release whose index has no machine. */
  machine?: unknown;
  program: string;
  sourceSha256?: string;
  /** A stored blob of the release. */
  read(asset: Readonly<StoredBlob>): Promise<Uint8Array>;
  /** Exactly these bytes of a pack. */
  range(pack: string, at: number, length: number): Promise<Uint8Array>;
  /** A tighter limit on the file, stored and expanded. */
  maxBytes?: number;
}
const LARGEST = 64 << 20, LARGEST_INDEX = 16 << 20;
const sha256 = async (bytes: Uint8Array) => new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource));

function placeOf(index: Index, path: string, limit: number) {
  const files = index.files.filter(file => file.path === path), [file] = files;
  if (!path.startsWith('/') || files.length !== 1) throw new Error(`${path} is not one file of the release`);
  if (!file!.len || file!.size > limit || file!.len > limit) throw new RangeError(`${path} is outside the size allowed`);
  const pack = index.packs[file!.pack], entries = entriesOf(index)[file!.pack], entry = entries?.get(file!.at);
  const table = (entries?.size ?? 0) * LINE;
  if (!pack || !/^[0-9a-f]{64}\.pack$/.test(pack.name) || !entry || entry.len !== file!.len || table > file!.at ||
      table > LARGEST_INDEX || file!.at + file!.len > pack.bytes || file!.raw && file!.len !== file!.size) throw new Error(`${path} has no valid place in its pack`);
  return {file: file!, pack: pack.name, line: entry.line, table};
}

/** Whether nobody in particular may run it: the program has no more right to the release than a stranger to it. */
function mayRun(index: Index, {path, mode}: Index['files'][number]): boolean {
  // A program that would change who runs it is not one to run here.
  if (!(mode & 0o001) || mode & 0o6000) return false;
  return index.dirs.every(dir => (dir.mode & 0o001) !== 0 || !path.startsWith(dir.path === '/' ? '/' : dir.path + '/'));
}

/** The program, ready to run any number of times on descriptors the caller holds. */
export async function preparePackedFile(request: PackedFileRequest) {
  const {program, sourceSha256, maxBytes: limit = LARGEST} = request;
  const read = request.read.bind(request), range = request.range.bind(request);
  if (!Number.isSafeInteger(limit) || limit <= 0 || limit > LARGEST) throw new RangeError('invalid file size limit');
  const named = releaseIndexAsset(request.about), stored = Uint8Array.from(request.index);
  if (stored.length !== named.size || stored.length > LARGEST_INDEX || await digest(stored) !== named.sha256) throw new Error('not the index the release names');
  const index = readReleaseIndex(stored, request.about), machine = readMachine(index.machine ?? request.machine);
  const {file, pack, line, table: width} = placeOf(index, program, limit);
  if (!mayRun(index, file)) throw new Refused(E.ACCES);

  const blob = async (name: 'compiler' | 'decoder') => {
    const {path, sha256, size, bytes} = machine[name], given = await read(Object.freeze({path, sha256, size}));
    if (!(given instanceof Uint8Array) || given.length !== size) throw new Error(`wrong size of the ${name}`);
    const owned = Uint8Array.from(given);
    if (await digest(owned) !== sha256) throw new Error(`not the ${name} the release names`);
    const {bytes: expanded} = await checkAsset(owned, true);
    if (expanded.length !== bytes) throw new Error(`wrong size of the ${name}`);
    return expanded;
  };
  const piece = async (at: number, length: number) => {
    const bytes = await range(pack, at, length);
    if (!(bytes instanceof Uint8Array) || bytes.length !== length) throw new Error('wrong length of a pack range');
    return Uint8Array.from(bytes);
  };
  const translate = await openUserspace(await blob('compiler'));
  const table = await piece(0, width);
  checkTableDigest(await sha256(table), pack);
  const bytes = await piece(file.at, file.len);
  checkFileDigest(await sha256(bytes), table, line, pack);
  const elf = file.raw ? bytes : (await openDecoder(await blob('decoder')))(bytes, file.size);
  if (sourceSha256 !== undefined && await digest(elf) !== sourceSha256) throw new Error('not the program asked for');
  const image = translate(elf);
  return (fds: FdTable, options: ProcessInput = {}): Promise<number> => {
    const input = {...options, argv: options.argv ?? [program]};
    return runProgram(() => startUserspace(image, input), fds);
  };
}
