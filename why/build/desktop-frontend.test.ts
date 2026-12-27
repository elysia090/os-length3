import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

// Build the frontend that `tauri build` embeds, not a web build pretending to have IPC.
// A small public directory checks what gets copied even when a developer has a full web root locally.
test('the Tauri frontend embeds the translated Worker, not the browser Core or an indexed root', () => {
  const root = mkdtempSync(join(tmpdir(), 'why-desktop-frontend-'));
  try {
    const repository = fileURLToPath(new URL('../..', import.meta.url));
    const out = join(root, 'out'), publicDir = join(root, 'public');
    mkdirSync(join(publicDir, 'webroot'), {recursive: true});
    writeFileSync(join(publicDir, 'webroot', 'webroot.json'), '{}');
    writeFileSync(join(publicDir, 'ordinary.txt'), 'desktop asset');
    const probe = `
      import {build} from 'vite';
      const [outDir, publicDir] = process.argv.slice(1);
      const files = [], modules = [];
      await build({
        configFile: 'why/app/vite.config.ts', publicDir, logLevel: 'warn',
        build: {outDir, emptyOutDir: true},
        plugins: [{name: 'observe-desktop', generateBundle(_options, bundle) {
          for (const item of Object.values(bundle)) {
            files.push(item.fileName);
            if (item.type === 'chunk') modules.push(...item.moduleIds.map(p => p.replaceAll('\\\\', '/')));
          }
        }}],
      });
      console.log(JSON.stringify({files, modules}));
    `;
    const env: NodeJS.ProcessEnv = {...process.env, TAURI_ENV_PLATFORM: 'windows'};
    delete env.WHY_INDEXED_WEBROOT;
    delete env.WHY_INDEXED_WEBROOT_SHA256;
    delete env.VITE_LENGTH3_REMOTE;
    const run = (dir: string, childEnv: NodeJS.ProcessEnv) =>
      spawnSync(process.execPath, ['--input-type=module', '--eval', probe, dir, publicDir],
        {cwd: repository, env: childEnv, encoding: 'utf8', timeout: 25_000});
    const result = run(out, env);
    assert.equal(result.status, 0, result.stderr || String(result.error));
    const {files, modules}: {files: string[]; modules: string[]} = JSON.parse(result.stdout.trim());
    const has = (name: string) => modules.some(p => p.endsWith('/' + name));
    for (const name of ['why/api/tauri.ts', 'why/prompt/userland.ts', 'ricebox/distribution/runtime/root.ts']) {
      assert.ok(has(name), name);
    }
    for (const name of ['why/api/spawn.ts', 'why/api/tauri.web.ts', 'why/prompt/userland.indexed.ts']) {
      assert.ok(!has(name), name);
    }
    const worker = files.find(name => /^assets\/worker-.*\.js$/.test(name));
    assert.ok(worker && existsSync(join(out, worker)), 'the archive guest Worker is packaged');
    assert.ok(files.some(name => name.endsWith('.js') && name !== worker &&
      readFileSync(join(out, name), 'utf8').includes(worker)), 'the desktop frontend points at the packaged Worker');
    assert.ok(!files.some(name => name.includes('why_core_web') || name.startsWith('ricebox-js/')));
    assert.ok(!existsSync(join(out, 'webroot')), 'the desktop package reads the Remote, not a bundled web root');
    assert.equal(readFileSync(join(out, 'ordinary.txt'), 'utf8'), 'desktop asset');
    assert.doesNotMatch(readFileSync(join(out, 'index.html'), 'utf8'), /http-equiv="Content-Security-Policy"/i, 'Tauri supplies the desktop policy');

    const refused = join(root, 'refused');
    const indexed = run(refused, {...env, WHY_INDEXED_WEBROOT: publicDir, WHY_INDEXED_WEBROOT_SHA256: '1'.repeat(64)});
    assert.equal(indexed.status, 1, indexed.stdout || String(indexed.error));
    assert.match(indexed.stderr, /WHY indexed browser requires .* in a web build/);
    assert.ok(!existsSync(refused), 'an unsupported desktop profile emits no artifact');
  } finally { rmSync(root, {recursive: true, force: true}); }
});
