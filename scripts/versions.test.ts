// Why, the legacy OS Length3 release, and the independent Ricebox producer each have a version source.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

const read = (path: string): string => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');

test("why's version is why/VERSION's in each of its manifests", () => {
  const version = read('why/VERSION').trim();
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.equal(JSON.parse(read('package.json')).version, version);
  const npmLock = JSON.parse(read('package-lock.json'));
  assert.equal(npmLock.version, version, 'npm lock');
  assert.equal(npmLock.packages[''].version, version, 'npm lock root package');
  assert.equal(JSON.parse(read('why/desktop/tauri.conf.json')).version, version);
  for (const crate of ['why', 'why/api/web', 'why/cli', 'why/desktop']) {
    assert.equal(/^version = "([^"]+)"/m.exec(read(`${crate}/Cargo.toml`))?.[1], version, crate);
  }
  const cargoLock = read('Cargo.lock').split('[[package]]');
  for (const name of ['why', 'why-core', 'why-core-web', 'why-desktop']) {
    const entry = cargoLock.find(section => section.includes(`\nname = "${name}"\n`));
    assert.equal(/^version = "([^"]+)"/m.exec(entry ?? '')?.[1], version, `Cargo.lock: ${name}`);
  }
});

test('Ricebox has its own version while Why keeps the legacy release default', () => {
  const version = read('ricebox/distribution/RELEASE').trim();
  const legacy = read('why/LEGACY_RELEASE').trim();
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.match(legacy, /^\d+\.\d+\.\d+$/);
  assert.equal(/^version = "([^"]+)"/m.exec(read('ricebox/distribution/Cargo.toml'))?.[1], version);
  const ricebox = read('Cargo.lock').split('[[package]]').find(section => section.includes('\nname = "ricebox"\n'));
  assert.equal(/^version = "([^"]+)"/m.exec(ricebox ?? '')?.[1], version);
  assert.match(read('.github/workflows/release.yml'), /paths: \['why\/LEGACY_RELEASE',/);
});

test('a local version does not bypass the public-release readiness gate', () => {
  const release = fileURLToPath(new URL('../why/build/release.sh', import.meta.url)), work = mkdtempSync(join(tmpdir(), 'release-gate-'));
  try {
    const version = read('ricebox/distribution/RELEASE').trim();
    const result = spawnSync('sh', [release, version, work], {encoding: 'utf8', env: {...process.env, GITHUB_SHA: '0'.repeat(40)}});
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /not ready for release/);
  } finally { rmSync(work, {recursive: true, force: true}); }
});
  const outstanding = owed().length;
  assert.equal(result.status, outstanding ? 1 : 0, result.stderr);
  if (outstanding) assert.match(result.stderr, new RegExp(`${outstanding} owed`));
  assert.match(read('why/build/release.sh'), /0\.\[0-5\]\.\*\) node ricebox\/sods\/runtime\/targets\.ts --owed/);
});
