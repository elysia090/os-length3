import assert from 'node:assert/strict';
import {test} from 'node:test';
import shared from './templates.json' with {type: 'json'};
import {isIssues, Observed, plainPart, renamed, shownEntries, templateFiles, validName, type Change, type RepoStore, type Template} from './repos.ts';

test('repo names match the native rule', () => {
  assert.ok(validName('my-repo_1.0'));
  for (const bad of ['', '.git', 'a/b', 'a b', 'x'.repeat(65)]) assert.ok(!validName(bad), bad);
});

test('a new or renamed file or folder is one plain part, as core\'s add takes it', () => {
  for (const ok of ['a.md', 'Makefile', 'my notes.txt', 'ノート.md']) assert.ok(plainPart(ok), ok);
  for (const bad of ['', '.env', '..', 'a/b', 'a\\b', '.git', 'GIT~1', '.git. ']) assert.ok(!plainPart(bad), bad);
  assert.equal(renamed('src/main.c', 'hello.c'), 'src/hello.c');
  assert.equal(renamed('README.md', 'READ.md'), 'READ.md');
});

test('templates hold the repo\'s own files, never inbox or TODO', () => {
  for (const t of shared as {id: Template; dirs: string[]; files: string[][]}[]) {
    const files = templateFiles('r', t.id);
    assert.ok(files.has('README.md') && !files.has('inbox.md') && !files.has('TODO.md'), t.id);
    // What the template names is exactly what is made: its files and its folders.
    assert.deepEqual([...files.keys()].sort(), [...t.files.map(([p]) => p), ...t.dirs].sort(), t.id);
  }
});

test('a repo\'s issues are not among its files where files are shown: its issue/ at the top, never one deeper', () => {
  const e = (name: string, kind: 'dir' | 'file' = 'dir') => ({name, kind, size: 0});
  assert.deepEqual(shownEntries('', [e('docs'), e('issue'), e('issues'), e('README.md', 'file')]).map((x) => x.name), ['docs', 'issues', 'README.md']);
  assert.deepEqual(shownEntries('issue', [e('001.md', 'file')]), []);
  assert.deepEqual(shownEntries('docs', [e('issue')]).map((x) => x.name), ['issue']);
  for (const [path, is] of [['issue', true], ['issue/001.md', true], ['issues', false], ['docs/issue', false], ['', false]] as const) assert.equal(isIssues(path), is, path);
});

test('outside probes announce the pending path synchronously and never publish a superseded read', async () => {
  const calls: string[] = [];
  let release!: () => void;
  const delayed = new Promise<void>((r) => { release = r; });
  let reads = 0;
  const store = new Observed({
    read: async () => {
      calls.push('read');
      if (++reads === 1) { await delayed; return {text: 'old', size: 3, truncated: false}; }
      return {text: 'new', size: 3, truncated: false};
    },
  } as unknown as RepoStore);
  store.changes.addEventListener('paths-changing', () => calls.push('notice'));
  store.changes.addEventListener('change', (e) => {
    const c = (e as CustomEvent<Change>).detail;
    if (c.what === 'file') calls.push(c.text);
  });
  const old = store.changedPaths('repo', ['src/main.c']);
  assert.deepEqual(calls, ['notice', 'read']);
  await store.changedPaths('repo', ['src/main.c']);
  release();
  await old;
  assert.deepEqual(calls, ['notice', 'read', 'notice', 'read', 'new']);
});

test('an outside read failure only removes a path after authoritative absence', async () => {
  const probes: string[] = [];
  const store = new Observed({
    read: async (_repo: string, path: string) => {
      probes.push('read:' + path);
      if (path === 'empty') return {text:'',size:0,truncated:false};
      if (path === 'bytes') return {text:null,size:1,truncated:false};
      throw Error('content read failed');
    },
    kind: async (_repo: string, path: string) => {
      probes.push('kind:' + path);
      if (path === 'gone') return 'missing';
      if (path === 'folder') return 'dir';
      if (path === 'present') return 'present';
      throw Error('metadata cannot be read');
    },
    tree: () => assert.fail('a notification must not enumerate siblings or a folder'),
  } as unknown as RepoStore);
  const seen: Change[] = [];
  store.changes.addEventListener('change', e => seen.push((e as CustomEvent<Change>).detail));
  await store.changedPaths('repo',['empty','bytes','gone','folder','present','maybe','other'],'peer');
  assert.deepEqual(seen.map(c => [c.path,c.what]), [
    ['empty','file'], ['bytes','unread'], ['gone','removed'], ['folder','dir'], ['present','unread'], ['','repo'],
  ]);
  assert.deepEqual(probes, [
    'read:empty','read:bytes','read:gone','kind:gone','read:folder','kind:folder','read:present','kind:present',
    'read:maybe','kind:maybe','read:other','kind:other',
  ]);
});

test('a superseded metadata lookup cannot close a file reported by a newer notice', async () => {
  const admitted = Promise.withResolvers<void>(), later = Promise.withResolvers<'missing'>();
  let reads = 0;
  const store = new Observed({
    read: async () => {
      if (++reads === 1) throw Error('content read failed');
      return {text:'new bytes',size:9,truncated:false};
    },
    kind: () => { admitted.resolve(); return later.promise; },
  } as unknown as RepoStore);
  const seen: Change[] = [];
  store.changes.addEventListener('change', e => seen.push((e as CustomEvent<Change>).detail));
  const old = store.changedPaths('repo',['paper'],'peer');
  await admitted.promise;
  await store.changedPaths('repo',['paper'],'peer');
  later.resolve('missing');
  await old;
  assert.deepEqual(seen.map(c => [c.what,c.path]),[['file','paper']]);
});
