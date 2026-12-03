import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {type PublishedActivation} from '../../format/activation.ts';
import {pagePath, type Page, type PageRef} from '../../format/namespace.ts';
import {publishedDirectory} from '../indexed-browser.ts';

const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');
const mode = 0o755, gen = '0'.repeat(64), base = 'https://seed.test/webroot/';
function fixture() {
  const pages = new Map<string, Uint8Array>();
  const page = (page: Page): PageRef => {
    const b = new TextEncoder().encode(JSON.stringify(page)), ref = {sha256: sha(b), size: b.length};
    pages.set(pagePath(ref), b); return ref;
  };
  const local = page({v: 1, rows: [{kind: 'l', name: 'alias', target: 'elsewhere'}]});
  const remote = page({v: 1, rows: [{kind: 'l', name: 'spare', target: 'different'}]});
  const root = page({v: 1, rows: [
    {kind: 'd', name: 'etc', mode, nlink: 2, count: 1, page: local},
    {kind: 'd', name: 'usr', mode, nlink: 2, count: 1, page: remote},
  ]});
  const blob = {path: 'blobs/' + gen + '.bin', sha256: gen, size: 8};
  const data = {root: {v: 1, generation: gen, release: {name:'test', version:'0', sha256:gen, file:'demo.tar', bytes:0, root:{name:'Demo',profile:''}},
    maker: blob, translator: {...blob, bytes:8}, tree: {kind:'d', name:'/', mode, count:2, nlink:4, page:root}, fingerprints:null},
    program:'/usr/bin/bash', first:null, seed:{[root.sha256]:new TextDecoder().decode(pages.get(pagePath(root))!)}};
  const body = JSON.stringify(data);
  const launch: PublishedActivation = {version:2, body, sha256:sha(Buffer.from(body))};
  return {launch, pages, local};
}
test('published System listing pins its seed and fetches only the selected directory, never file bodies', async () => {
  const {launch,pages,local} = fixture(), seen: string[] = [];
  const get: typeof fetch = async url => {
    const path = String(url).slice(base.length);
    seen.push(path); return new Response(new Uint8Array(pages.get(path)!));
  };
  const view = await publishedDirectory(launch,base,get);
  assert.deepEqual((await view.list('/')).map(x=>x.path), ['/etc','/usr']);
  assert.deepEqual(await view.list('/nonexistent'), []);
  assert.deepEqual(seen, []);
  const [one, two] = await Promise.all([view.list('/etc'),view.list('/etc')]);
  const expected = [{kind:'link',name:'alias',path:'/etc/alias',target:'elsewhere'}];
  assert.deepEqual(one, expected);assert.deepEqual(two, expected);
  assert.deepEqual(await view.list('/etc/alias'), []);
  assert.deepEqual(seen, [pagePath(local)]);
  await assert.rejects(publishedDirectory({...launch,sha256:'f'.repeat(64)},base,get), /bootstrap digest/);
  assert.deepEqual(seen, [pagePath(local)]);
});
