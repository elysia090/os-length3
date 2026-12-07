// Build-only opt-in. The normal browser profile remains unchanged; this
// build stages exactly one Sods Worker, never the indexed/archive guest.
import {cpSync, readdirSync, realpathSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {normalizePath, type Plugin} from 'vite';
import {buildSystemPromptWorker} from '../../ricebox/distribution/build/published-worker.ts';
import {visitSystemRelease} from '../../ricebox/distribution/deployment/assets.ts';
import {publishedWorkerPath} from '../../ricebox/distribution/format/worker-route.ts';
import {contains, physical} from './published-webroot.ts';

export function systemWebroot(host: 'web' | 'native', directory?: string, pin?: string): Plugin {
  if (host !== 'web' || !directory || !pin || !/^[a-f0-9]{64}$/.test(pin)) {
    throw new Error('WHY system console requires WHY_SYSTEM_CAPSULE and WHY_SYSTEM_CAPSULE_SHA256 in a web build');
  }
  const source = realpathSync(directory);
  const entry = normalizePath(fileURLToPath(new URL('../prompt/userland.ts', import.meta.url)));
  const replacement = fileURLToPath(new URL('../prompt/userland.system.ts', import.meta.url));
  const repository = fileURLToPath(new URL('../..', import.meta.url));
  let material = new Map<string, Buffer>(), publicDir: string;
  return {
    name: 'why-system-console',
    enforce: 'pre',
    async config(_config, env) {
      if (env.command !== 'build') throw new Error('WHY system console is a build-only profile');
      visitSystemRelease(source, pin, (name, bytes) => {
        if (material.has(name)) throw new Error('Duplicate system capsule asset: ' + name);
        material.set(name, bytes);
      });
      material.set(publishedWorkerPath, await buildSystemPromptWorker(repository));
      return {define: {__WHY_SYSTEM_RELEASE__: JSON.stringify(pin)}, build: {copyPublicDir: false}};
    },
    configResolved(config) {
      const out = physical(resolve(config.root, config.build.outDir));
      publicDir = config.publicDir;
      if (contains(out, source) || (publicDir && contains(out, physical(publicDir))))
        throw new Error('WHY build output would overwrite its system capsule or public source');
    },
    async resolveId(specifier, importer, options) {
      if (!importer || !specifier.endsWith('/userland.ts')) return;
      const selected = await this.resolve(specifier, importer, {...options, skipSelf: true});
      if (selected && normalizePath(selected.id) === entry) return replacement;
    },
    generateBundle(_options, bundle) {
      for (const [fileName, source] of material) {
        if (Object.hasOwn(bundle, fileName)) throw new Error('WHY system guest asset collides with ' + fileName);
        this.emitFile({type: 'asset', fileName, source});
      }
      material = new Map();
    },
    writeBundle({dir}) {
      if (!dir) throw new Error('WHY system console needs a directory output');
      if (publicDir) for (const name of readdirSync(publicDir)) if (name !== 'webroot') {
        cpSync(join(publicDir, name), join(dir, name), {recursive: true, force: false, errorOnExist: true});
      }
    },
  };
}
