import {join, resolve} from 'node:path';

/** Select the selftest's input and output; the production Vite plugin still validates the indexed release. */
export function browserProfile(repository: string, env: NodeJS.ProcessEnv) {
  const source = env.WHY_INDEXED_WEBROOT, pin = env.WHY_INDEXED_WEBROOT_SHA256;
  const tests = join(repository, 'why', 'test', 'app');
  if (source === undefined && pin === undefined) {
    return {kind: 'archive' as const, root: join(repository, 'why', 'app', 'public', 'webroot'), out: join(tests, '.dist')};
  }
  if (!source || !pin || !/^[a-f0-9]{64}$/.test(pin)) {
    throw new Error('Indexed WHY selftest needs both WHY_INDEXED_WEBROOT and WHY_INDEXED_WEBROOT_SHA256');
  }
  return {kind: 'indexed' as const, root: resolve(repository, source), out: join(tests, '.dist-indexed')};
}

/** Preview serves the already-built profile; the opt-in settings are build inputs, not a development server mode. */
export function previewEnvironment(env: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  const {WHY_INDEXED_WEBROOT: _source, WHY_INDEXED_WEBROOT_SHA256: _pin, ...preview} = env;
  return preview;
}
