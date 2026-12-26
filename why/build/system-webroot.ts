// Build-only opt-in. The normal browser profile remains unchanged; this
// build stages exactly one Worker, never the page's own guest.
import {cpSync, lstatSync, readdirSync, realpathSync} from 'node:fs';
import {dirname, isAbsolute, join, relative, resolve, sep} from 'node:path';
import {fileURLToPath} from 'node:url';
import {normalizePath, type Plugin} from 'vite';
import {buildSystemPromptWorker} from '../../ricebox/distribution/build/system-worker.ts';
import {visitSystemRelease} from '../../ricebox/distribution/deployment/assets.ts';
import {systemWorkerPath} from '../../ricebox/distribution/format/system-prompt-route.ts';

// Resolve through any existing ancestor before Vite clears its output;
// an explicit source must never be that output or be located inside it.
const physical = (path: string): string => lstatSync(path, {throwIfNoEntry: false})
  ? realpathSync(path) : join(physical(dirname(path)), relative(dirname(path), path));
const contains = (parent: string, path: string): boolean => {
  const rel = relative(parent, path);
  return !isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + sep);
};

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
      material.set(systemWorkerPath, await buildSystemPromptWorker(repository));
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
