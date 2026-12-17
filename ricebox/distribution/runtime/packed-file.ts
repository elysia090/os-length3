// Original static executable, not a system boot, dynamic loader or AOT fallback.
// Its own pinned index supplies the namespace, mode, hard links and stored bytes.
import {Vfs,mountTarget} from '../../tslinux/files.ts';
import {openFileCommands} from '../../tslinux/file-commands.ts';
import {canonicalPackedFileSet} from '../format/executable-source.ts';
import {blobAsset,releaseIndexAsset,readReleaseIndex,type About,type Index,type StoredBlob} from '../format/manifest.ts';
import {mountPackFiles} from '../format/mount.ts';
import {checkFileDigest,checkTableDigest,entriesOf,LINE} from '../format/pack.ts';
import {inflateExact} from './framed-aot.ts';
import {digestBytes,ownedInput,openPackCodec,verifyBytes,FILE_MEMBER_LIMIT,type PinnedBytes} from './pack-codec.ts';

interface Selection {
  about: Pick<About,'index'|'sha256'|'version'>;
  index: PinnedBytes;
  program: string;
  sourceSha256?: string;
  /** Exactly this index-selected pack range, never a whole-response fallback. */
  range(pack: string, at: number, len: number): Promise<Uint8Array>;
  /** Optional tighter limit on both stored and decoded bytes. */
  maxMemberBytes?: number;
}
export interface PackedFileRequest extends Selection {compiler: PinnedBytes; codec?: PinnedBytes}
type Selected = Omit<Selection,'about'|'index'>;
interface Tools {
  compilerPin: string;
  compiler(): Promise<Uint8Array<ArrayBuffer>>;
  codec?: {pin:string;size:number;open():ReturnType<typeof openPackCodec>};
}
const MAX_INDEX=16<<20, MAX_COMPILER=16<<20;
const selection=({program,range,sourceSha256,maxMemberBytes}:Selection):Selected=>({program,range,sourceSha256,maxMemberBytes});

async function checkedIndex(about: Selection['about'], stored: PinnedBytes): Promise<Index> {
  const descriptor=releaseIndexAsset(about), identity={sha256:about.sha256,version:about.version};
  if (stored.sha256!==descriptor.sha256 || stored.bytes.length!==descriptor.size) throw new Error('wrong release index identity');
  return readReleaseIndex(await ownedInput(stored,MAX_INDEX,'release index'),identity);
}

/** Mount an existing release with independently pinned current tools. Do not
 * read that release's former compiler or whole-program inventory. */
export async function preparePackedFile(request: PackedFileRequest) {
  // Capture pins before any await. A later mutation cannot substitute a pin.
  const compiler={...request.compiler}, codec=request.codec && {...request.codec}, options=selection(request);
  const index=await checkedIndex(request.about,request.index);
  return fromIndex(index,options,{
    compilerPin:compiler.sha256, compiler:()=>ownedInput(compiler,MAX_COMPILER,'userspace compiler'),
    codec:codec && {pin:codec.sha256,size:codec.bytes.length,open:()=>openPackCodec(codec)},
  });
}

/** Consume a current source release's indexed, content-addressed tools.
 * Existing releases that lack this descriptor must explicitly supply current tools. */
export async function prepareStagedFile(request: Selection & {read(asset:Readonly<StoredBlob>):Promise<Uint8Array>}) {
  const {read}=request, options=selection(request), index=await checkedIndex(request.about,request.index);
  const staged=index.originalFileCodec;
  if (!staged || index.translator.name!=='sods') throw new Error('release does not declare original-file tools');
  const compiler=blobAsset(index.translator), codec=blobAsset(staged.module);
  const expected=index.translator.bytes, compilerPin=index.translator.wasm;
  if (!Number.isSafeInteger(expected) || expected<8 || expected>MAX_COMPILER || compiler.size>MAX_COMPILER ||
      !/^[a-f0-9]{64}$/.test(compilerPin)) throw new Error('invalid staged userspace compiler');
  const get=async(asset:StoredBlob) => {
    const bytes=await read(Object.freeze({...asset}));
    if (!(bytes instanceof Uint8Array) || bytes.byteLength!==asset.size) throw new Error('wrong staged tool size');
    return bytes;
  };
  return fromIndex(index,options,{
    compilerPin,compiler:async()=>{
      const stored=await ownedInput({bytes:await get(compiler),sha256:compiler.sha256},MAX_COMPILER,'stored userspace compiler');
      const wasm=await inflateExact(stored,expected,new AbortController().signal);
      // Already owned output of bounded inflation: verify it in place.
      await verifyBytes(wasm,compilerPin,'userspace compiler'); return wasm;
    },
    codec:{pin:codec.sha256,size:codec.size,open:async()=>openPackCodec({bytes:await get(codec),sha256:codec.sha256})},
  });
}

async function fromIndex(index: Index,{program,range,sourceSha256,maxMemberBytes}:Selected,tools:Tools) {
  const limit=maxMemberBytes ?? FILE_MEMBER_LIMIT;
  if (!Number.isSafeInteger(limit) || limit<=0 || limit>FILE_MEMBER_LIMIT) throw new RangeError('bad file command cap');
  if (index.originalFileCodec && (tools.compilerPin!==index.translator.wasm ||
      (tools.codec && (tools.codec.pin!==index.originalFileCodec.module.sha256 || tools.codec.size!==index.originalFileCodec.module.size))))
    throw new Error('file command tools do not match the producing release');
  const [source]=canonicalPackedFileSet(index,[program]), file=index.files.find(item=>item.path===program)!;
  if (!source || !file.len || file.size>limit || file.len>limit) throw new RangeError('pack member outside configured size');
  if (!file.raw && !tools.codec) throw new Error('compressed file requires a pinned pack codec');
  const pack=index.packs[file.pack]!, entries=entriesOf(index)[file.pack]!, line=entries.get(file.at), width=entries.size*LINE;
  if (!line || line.len!==file.len || width>file.at || width>MAX_INDEX) throw new Error('invalid file command pack table');
  const read=async(at:number,len:number)=>{
    const bytes=await range(pack.name,at,len);
    if (!(bytes instanceof Uint8Array) || bytes.byteLength!==len) throw new Error('wrong pack range length');
    return Uint8Array.from(bytes); // transfer a lent range to this command exactly once
  };
  let original:Uint8Array|undefined;
  const vfs=new Vfs();
  mountPackFiles(mountTarget(vfs),index,f=>{
    if (!original || f.pack!==file.pack || f.at!==file.at || f.len!==file.len || f.size!==file.size)
      throw new RangeError('file bytes were not requested for this command');
    return original;
  });
  const prepare=await openFileCommands(await tools.compiler());
  return prepare(vfs,program,async()=>{
    const table=await read(0,width);
    checkTableDigest(await digestBytes(table),pack.name);
    const stored=await read(file.at,file.len);
    checkFileDigest(await digestBytes(stored),table,line.line,pack.name);
    // Raw files never fetch/compile the codec. A verified compressed file
    // crosses its private Wasm memory once in each direction.
    const bytes=file.raw ? stored : (await tools.codec!.open())(stored,file.size);
    if (bytes.length!==file.size) throw new Error('wrong decoded source size');
    if (sourceSha256!==undefined) await verifyBytes(bytes,sourceSha256,'original executable');
    original=bytes;
  });
}
