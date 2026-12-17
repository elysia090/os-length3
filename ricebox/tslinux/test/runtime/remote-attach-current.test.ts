import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {test} from 'node:test';
import {CH, OP} from '../../kernel/channel.ts';
import {Vfs} from '../../kernel/fs.ts';
import {RemoteKernel} from '../../kernel/remote.ts';
import {prepareKernelImage} from '../../../host/wasm-image.ts';
import {loadTranslator} from '../../../sods/runtime/translation/translator.ts';

const artifact = process.env.SODS_CURRENT_TRANSLATOR_WASM;
const translatorModule = artifact === undefined ? undefined : new WebAssembly.Module(readFileSync(artifact));

for (const mode of ['whole', 'incremental'] as const) {
  test(`CPU Workers run ${mode} code and attach only the late slots they need`, {skip: !translatorModule, timeout: 30_000}, async () => {
    assert.ok(translatorModule);
    const dir = mkdtempSync(join(tmpdir(), 'sods-remote-attach-'));
    try {
      const source = fileURLToPath(new URL('../fixtures/remote-attach/program.S', import.meta.url));
      const path = join(dir, 'program.elf');
      execFileSync(process.env.SODS_FIXTURE_CC ?? 'musl-gcc', [
        '-nostdlib', '-static', '-no-pie', '-s', '-Wl,--build-id=none', '-Wl,-e,_start', source, '-o', path,
      ], {timeout: 15_000});
      assert.equal(execFileSync(path, {timeout: 15_000}).length, 0);
      const elf = readFileSync(path), translator = await loadTranslator(translatorModule);
      const vfs = new Vfs(), file = vfs.writeFile('/program', elf, 0o755);
      const kernel = new RemoteKernel({vfs, x87: translatorModule, spares: 0,
        translate: mode === 'incremental' ? translator : undefined,
        console: {write() { assert.fail('unexpected guest output'); }, read: () => new Uint8Array(0)}});
      try {
        if (mode === 'whole') {
          const {wasm, segments} = prepareKernelImage(translator.whole(elf), {shared: true});
          kernel.prebuilt(file, new WebAssembly.Module(wasm), segments);
        }
        const requests: {tid: number; op: number; arg: bigint}[] = [], handle = kernel.handle;
        kernel.handle = task => {
          const op = task.i32[CH.OP];
          if (op === OP.SYSCALL || op === OP.MISS || op === OP.MODULE) {
            requests.push({tid: task.tid, op, arg: task.i64[op === OP.SYSCALL ? CH.NR : CH.ARG0]});
          }
          handle.call(kernel, task);
        };
        assert.equal(await kernel.spawn('/program', ['/program'], [], '/'), 0);
        const parent = requests.find(r => r.op === OP.SYSCALL && r.arg === 39n)?.tid;
        const parentMarker = requests.findIndex(r => r.tid === parent && r.op === OP.SYSCALL && r.arg === 110n);
        assert.ok(parent !== undefined && parentMarker >= 0, 'parent resumed after its real wait4');
        const misses = requests.filter(r => r.op === OP.MISS);
        const modules = (tid: number, from = 0, to = requests.length) =>
          requests.slice(from, to).filter(r => r.tid === tid && r.op === OP.MODULE).map(r => r.arg);
        if (mode === 'whole') {
          assert.deepEqual(misses, []);
          assert.equal(requests.some(r => r.op === OP.MODULE), false);
        } else {
          // An already translated target may still be a miss in a different
          // guest memory's dispatch cache. Only the first miss per address
          // discovers code; the transfer assertions detect any reloading.
          const reached = new Set<bigint>(), discoveries: typeof misses = [];
          for (const miss of misses) {
            if (reached.has(miss.arg)) continue;
            reached.add(miss.arg);
            discoveries.push(miss);
          }
          assert.equal(discoveries.length, 2);
          const [first, second] = discoveries;
          assert.notEqual(first.tid, parent, 'the child discovers the first target');
          assert.equal(second.tid, parent, 'the parent discovers the distinct second target');
          assert.notEqual(first.arg, second.arg);
          assert.deepEqual(modules(first.tid), [0n]);
          assert.deepEqual(modules(parent, 0, parentMarker), [0n], 'parent catches up before the next guest syscall');
          assert.deepEqual(modules(parent, parentMarker), [1n], 'later catch-up resumes at the pending slot');
        }
      } finally { kernel.close(); }
    } finally { rmSync(dir, {recursive: true, force: true}); }
  });
}
