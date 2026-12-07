import assert from 'node:assert/strict';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename, dirname, join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {test} from 'node:test';
import {build, normalizePath, type Plugin, type UserConfig} from 'vite';
import * as web from '../api/tauri.web.ts';

const why = fileURLToPath(new URL('../', import.meta.url));

test('both real bundler resolvers substitute only the designated host modules', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'why-host-resolve-'));
  const previous = process.env.TAURI_ENV_PLATFORM;
  try {
    for (const host of ['web', 'native'] as const) {
      if (host === 'native') process.env.TAURI_ENV_PLATFORM = 'linux'; else delete process.env.TAURI_ENV_PLATFORM;
      // Read the actual plugin selected by the app config for this build, not a copy of its path rules.
      const url = new URL('../app/vite.config.ts', import.meta.url);
      url.searchParams.set('build-host', host);
      const config = (await import(url.href) as {default: UserConfig}).default;
      const plugin = config.plugins?.find(p => p && typeof p === 'object' && 'name' in p && p.name === 'why-host') as Plugin;
      assert.ok(plugin);
      const probe: Plugin = {
        name: 'check-host-modules',
        async buildStart() {
          for (const [name, webSuffix, nativeSuffix] of [
            ['api/tauri', '.web.ts', '.ts'], ['api/spawn', '.ts', '.desktop.ts'], ['shipto/passkeys', '.ts', '.desktop.ts'],
          ] as const) {
            const parent = dirname(join(why, name)), file = basename(name) + '.ts';
            const selected = await this.resolve('./' + file, normalizePath(join(parent, 'importer.ts')));
            assert.equal(selected && normalizePath(selected.id), normalizePath(join(why, name + (host === 'web' ? webSuffix : nativeSuffix))));
            writeFileSync(join(dir, file), 'export {};');
            const decoy = await this.resolve('./' + file, normalizePath(join(dir, 'importer.ts')));
            assert.equal(decoy && normalizePath(decoy.id), normalizePath(join(dir, file)));
          }
        },
      };
      const entry = join(dir, 'entry.ts');
      writeFileSync(entry, 'export const ok = true;');
      await build({configFile: false, plugins: [plugin, probe], logLevel: 'silent', publicDir: false,
        build: {outDir: join(dir, 'out'), write: false, rolldownOptions: {input: entry}}});
    }
  } finally {
    if (previous === undefined) delete process.env.TAURI_ENV_PLATFORM; else process.env.TAURI_ENV_PLATFORM = previous;
    rmSync(dir, {recursive: true, force: true});
  }
});

test('the web adapter names no desktop window and clearly rejects desktop-only actions', async () => {
  await web.setWindowTitle('already the tab title');
  await assert.rejects(web.invoke('fixture'), /Only the desktop app/);
  await assert.rejects(web.writePromptInput(1, 'test'), /Only the desktop app/);
  await assert.rejects(web.listen('fixture', () => {}), /Only the desktop app/);
});
