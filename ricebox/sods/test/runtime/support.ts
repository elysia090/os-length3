// Independent Linux assembler/linker programs are the oracle. This helper
// knows transport and bytes, never x86 execution semantics.
import assert from 'node:assert/strict';
import {execFileSync, spawnSync, type SpawnSyncReturns} from 'node:child_process';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

import {instantiate, open, type RunResult} from '../../src/sdk/engine.ts';

export {instantiate};

export function readCompiler() {
  const compilerPath = process.env.SODS_WASM;
  assert(compilerPath, 'set SODS_WASM to the official compiler');
  return readFile(compilerPath);
}
export const module = await open(await readCompiler());

export interface Fixture<Native = SpawnSyncReturns<Buffer>> {
  bytes: Buffer<ArrayBuffer>;
  native: Native;
  symbols: Map<string, bigint>;
}
type NativeStdin = string | Uint8Array;
export function assemble(code: string, pie?: boolean, executeNative?: true, stdin?: NativeStdin): Promise<Fixture>;
export function assemble(code: string, pie: boolean, executeNative: false, stdin?: NativeStdin): Promise<Fixture<null>>;
export function assemble(code: string, pie: boolean, executeNative: boolean, stdin?: NativeStdin): Promise<Fixture<SpawnSyncReturns<Buffer> | null>>;
export async function assemble(code: string, pie = false, executeNative = true, stdin?: NativeStdin): Promise<Fixture<SpawnSyncReturns<Buffer> | null>> {
  return withExecutable(code, pie, async path => {
    const bytes = await readFile(path);
    const native = executeNative ? execute(path, stdin) : null;
    const symbols = new Map<string, bigint>();
    for (const line of execFileSync('nm', ['-n', path], {encoding: 'utf8'}).trim().split('\n')) {
      const [address, , name] = line.trim().split(/\s+/);
      symbols.set(name!, BigInt('0x' + address));
    }
    return {bytes, native, symbols};
  });
}

// A native-only comparison needs neither a copy of the ELF nor its symbols.
export function runNative(code: string) {
  return withExecutable(code, false, path => execute(path));
}

function execute(path: string, stdin?: NativeStdin) {
  return spawnSync(path, [], {timeout: 3000, input: stdin});
}

async function withExecutable<T>(code: string, pie: boolean, read: (path: string) => T | Promise<T>): Promise<T> {
  const dir = await mkdtemp(join(tmpdir(), 'sods-native-'));
  try {
    await writeFile(join(dir, 'test.s'), `.global _start
.text
_start:
${code}
`);
    execFileSync('as', ['--64', '-o', join(dir, 'test.o'), join(dir, 'test.s')]);
    execFileSync('ld', [
      ...(pie ? ['-pie', '--no-dynamic-linker'] : []), '-o', join(dir, 'test'),
      join(dir, 'test.o')
    ]);
    return await read(join(dir, 'test'));
  } finally {
    await rm(dir, {recursive: true, force: true});
  }
}
export async function equivalent(code: string, budgets: readonly number[] = [8192]) {
  const input = await assemble(code);
  assert.equal(input.native.signal, null);
  assert.equal(input.native.status, 37);
  for (const budget of budgets) {
    const chunks: Buffer[] = [];
    const r = instantiate(module, (_, b) => {
      chunks.push(Buffer.from(b));
      return b.length
    });
    r.load(input.bytes);
    let stop: RunResult | undefined;
    for (let n = 0; n < 100000; n++) {
      stop = r.run(budget);
      if (stop.code === 6) {
        await r.compilePending();
        continue;
      }
      if (stop.code !== 0) break;
    }
    assert(stop, "the finite-grant loop ran");
    assert.equal(stop.code, 1);
    assert.equal(stop.exit, 37);
    assert.deepEqual(Buffer.concat(chunks), input.native.stdout);
  }
}
export const report16 = `sub $16,%rsp
mov %rax,(%rsp)
mov %rbx,8(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
