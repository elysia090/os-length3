// The staged site is the launch authority. This header is derived from its
// pinned, verified distribution, not another release index or a trust root.
import {aotFraming} from './aot-frames.ts';
import {webExecutableSources} from './executable-source.ts';
import {blobAsset, releaseIndexAsset, requireStandardFileOwner, type About, type Blob,
  type ExecutableArtifact, type Index, type StoredBlob} from './manifest.ts';

export interface PublishedActivation {
  version: 1;
  release: Pick<About, 'sha256' | 'version' | 'index'>;
  maker: StoredBlob;
  translator: Blob;
  program: string;
  first: ExecutableArtifact | null;
}
const sha256 = /^[a-f0-9]{64}$/;
const path = (s: unknown): s is string => typeof s === 'string' && s.startsWith('/') &&
  s.length <= 4096 && !s.includes('\0') && s.slice(1).split('/').every(name => name && name !== '.' && name !== '..');
const decoded = (a: Blob): Blob => {
  const stored = blobAsset(a);
  if (!Number.isSafeInteger(a.bytes) || a.bytes < 8) throw new Error('Invalid activation decoded size');
  return {...stored, bytes: a.bytes};
};

export function publishedActivation(about: About, index: Index, program: string): PublishedActivation {
  if (!index.execution) throw new Error('Activation requires a published distribution');
  return readPublishedActivation({
    version: 1, release: {sha256: about.sha256, version: about.version, index: releaseIndexAsset(about)},
    maker: index.execution.maker, translator: index.translator, program,
    first: index.execution.programs.find(p => p.path === program) ?? null,
  });
}

/** Parse the authority before any work. Bytes cannot elect their own digest. */
export function readPublishedActivation(value: unknown): PublishedActivation {
  const a = value as PublishedActivation | null;
  if (!a || a.version !== 1 || !path(a.program) ||
      typeof a.release?.sha256 !== 'string' || !sha256.test(a.release.sha256) ||
      typeof a.release.version !== 'string' || !a.release.version || a.release.version.length > 128) {
    throw new Error('Invalid published activation identity');
  }
  requireStandardFileOwner(a);
  requireStandardFileOwner(a.release);
  const index = releaseIndexAsset(a.release), maker = blobAsset(a.maker), translator = decoded(a.translator);
  if (a.first !== null) {
    const first = a.first, from = first?.association;
    if (!first || first.path !== a.program || !from || from.version !== 1 || from.mode !== 'whole' ||
        typeof first.sha256 !== 'string' || !sha256.test(first.sha256) || from.sourceSha256 !== first.sha256 ||
        typeof from.origin !== 'string' || !/^[a-f0-9]{64}_[0-9]+_[0-9]+$/.test(from.origin) ||
        !Number.isSafeInteger(from.sourceBytes) || from.sourceBytes <= 0 || 'elf' in first) {
      throw new Error('Invalid published activation executable');
    }
    decoded(first.wasm);
    aotFraming(first.wasm);
  }
  return {version: 1, release: {sha256: a.release.sha256, version: a.release.version, index},
    maker, translator, program: a.program, first: a.first};
}

const sameBlob = (a: StoredBlob, b: StoredBlob) => a.path === b.path && a.sha256 === b.sha256 && a.size === b.size;
function layout(artifact: ExecutableArtifact) {
  const f = aotFraming(artifact.wasm);
  if (!f) return null;
  const frame = ({at, size, bytes, sha256}: (typeof f.code)[number]) => [at, size, bytes, sha256];
  return [f.version, f.shards?.map(s => [s.at, s.path, s.size, s.sha256]), f.code.map(frame),
    f.sharedHead && frame(f.sharedHead), f.data.map(part => [part.address, ...frame(part)])];
}

/** Rebind the header's parallel reads to the exact full index before making
 * them visible to the guest. A header cannot add to the executable inventory. */
export function bindPublishedActivation(a: PublishedActivation, index: Index) {
  if (!index.execution || index.version !== a.release.version || index.sha256 !== a.release.sha256 ||
      !sameBlob(a.maker, index.execution.maker) || !sameBlob(a.translator, index.translator) ||
      a.translator.bytes !== index.translator.bytes) throw new Error('Published activation does not match its release index');
  const programs = webExecutableSources(index);
  const initial = [...programs.values()].find(({source}) => source.path === a.program);
  if (initial) {
    const {source, program} = initial, first = a.first;
    if (!first || first.path !== source.path || first.sha256 !== source.sha256 ||
        first.association?.origin !== source.origin || first.association.sourceBytes !== source.size ||
        !sameBlob(first.wasm, program.wasm) || first.wasm.bytes !== program.wasm.bytes ||
        JSON.stringify(layout(first)) !== JSON.stringify(layout(program))) {
      throw new Error('Published activation first executable does not match its index');
    }
  } else if (a.first) throw new Error('Published activation executable is missing from its index');
  return {programs, initial};
}
