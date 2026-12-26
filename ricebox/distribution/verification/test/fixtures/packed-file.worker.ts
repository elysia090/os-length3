// A page's part in running one program of a release: it only fetches what is asked for.
import {preparePackedFile} from '../../../runtime/packed-file.ts';
import {Description, FdTable, File} from '../../../../tslinux/files.ts';

const get = async (path: string, range?: string) => {
  const answer = await fetch(new URL(path, location.origin + '/release/'), {headers: range ? {Range: range} : {}});
  if (answer.status !== (range ? 206 : 200)) throw new Error(`${path} answered ${answer.status}`);
  return new Uint8Array(await answer.arrayBuffer());
};
self.onmessage = async ({data: {program, argument}}: MessageEvent<{program: string; argument: string}>) => {
  const fds = new FdTable(), out = [new File(), new File()] as const;
  try {
    const about = JSON.parse(new TextDecoder().decode(await get('webroot.json')));
    out.forEach((node, i) => fds.install(new Description('file', {node, flags: 1}), {fd: i + 1}));
    const run = await preparePackedFile({about, index: await get(about.index.path), program, read: asset => get(asset.path),
      range: (pack, at, length) => get(`packs/${pack}`, `bytes=${at}-${at + length - 1}`)});
    const argv = [program, argument];
    self.postMessage({status: [await run(fds, {argv}), await run(fds, {argv})], out: out.map(file => [...file.bytes()])});
  } catch (error) { self.postMessage({failure: String(error)}); }
  finally { fds.letGo(); }
};
