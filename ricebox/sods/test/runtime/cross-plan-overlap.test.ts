import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test, type TestContext} from 'node:test';

import {openDirect} from '../../src/sdk/index.ts';
import {isDirect, mockInstance, wasmNumber, wasmWord} from './startup-observation.ts';
import {assemble, instantiate as makeReference, module} from './support.ts';

const launch = await openDirect(module);

// The even arm falls through into the tail. If it is compiled first, its
// recorded instruction span includes DEC and JNZ; warming the tail first
// instead gives it its own span. The measured loop is identical.
test('either compile order joins a diamond with a shared tail, including finite cuts', async t => {
  await runDiamond(t, 32_768, 180_269n, 2n);
});

test('a brief visit never generates a replacement for either compile order', async t => {
  await runDiamond(t, 1_024, 5_677n, 1n);
});

test('an exact closing-JNZ cut retains the join until the next positive grant', async t => {
  await runDiamond(t, 32_768, 180_269n, 2n, true);
});

test('the same exact cut does not promote a brief visit', async t => {
  await runDiamond(t, 1_024, 5_677n, 1n, true);
});

async function runDiamond(t: TestContext, laps: number, retired: bigint, generation: bigint, closingCut = false) {
  const fixture = await assemble(program(laps), false, false);
  const directory = await mkdtemp(join(tmpdir(), 'sods-overlap-'));
  t.after(() => rm(directory, {recursive: true, force: true}));
  const pc = (name: string) => {
    const value = fixture.symbols.get(name);
    assert(value !== undefined, 'missing native symbol: ' + name);
    return value;
  };
  const heads = ['root', 'odd', 'even', 'tail'];
  const cursorPcs = new Set([...heads, 'choose', 'odd_back', 'close'].map(pc));
  const singleSteps = closingCut ? 22 : 0; // two full odd/even pairs
  const grants = [...Array<number>(singleSteps).fill(1), 1, 2, 3, 4, 5, 6, 7, 1, 2, 3, 4, 5, 6];
  const toClose = ['root', 'choose', 'odd', 'odd_back', 'even', 'tail', 'close'].map(pc);

  let owner: WebAssembly.Exports | undefined;
  let cuts = 0;
  let cutState: bigint[] | undefined;
  let resumed = false;
  let reference: ReturnType<typeof makeReference> | undefined;
  const observedCuts = new Set<bigint>();
  mockInstance(t, (_module, _imports, instantiate) => {
    const instance = instantiate();
    const exports = instance.exports;
    if (!isDirect(exports)) return instance;
    owner = exports;
    return {exports: {...exports, sods_run_snapshot(grant: number, cooperative: number, slot: number) {
      const run = (n: number) => wasmNumber(exports, 'sods_run_snapshot', n, cooperative, slot);
      const arch = () => [
        wasmWord(exports, 'sods_pc'), wasmWord(exports, 'sods_flags'),
        ...Array.from({length: 16}, (_, r) => wasmWord(exports, 'sods_register', r)),
        wasmWord(exports, 'sods_work', 0), wasmWord(exports, 'sods_work', 10),
      ];
      const live = wasmWord(exports, 'sods_entry_generation', pc('root'));
      if (closingCut && grant && !resumed) {
        if (cutState) {
          assert.deepEqual(arch(), cutState);
          resumed = true;
          if (generation === 2n) {
            assert.equal(run(grant), 6, 'the original edge requests preparation before any further instruction');
            assert.deepEqual(arch(), cutState, 'preparation consumes no guest work');
            assert.notEqual(wasmWord(exports, 'sods_loop_request'), 0n);
            return 6;
          }
          assert.equal(run(1), 0, 'the brief visit remains below the admission floor');
          assert.equal(wasmWord(exports, 'sods_work', 10), cutState.at(-1)! + 1n);
          assert.equal(wasmWord(exports, 'sods_loop_request'), 0n);
          return 0;
        }
        const phase = toClose.indexOf(wasmWord(exports, 'sods_pc'));
        const counter = wasmWord(exports, 'sods_register', 1);
        if (phase >= 0 && live === 1n && counter > 1n) {
          const odd = Number(wasmWord(exports, 'sods_register', 0) & 1n);
          const throughJnz = [5 + odd, 4 + odd, 4, 3, 3, 2, 1][phase];
          const budget = Math.min(grant, throughJnz);
          const before = wasmWord(exports, 'sods_work', 10);
          const stop = run(budget);
          if (stop === 0 && budget === throughJnz && wasmWord(exports, 'sods_pc') === pc('root')) {
            assert.equal(wasmWord(exports, 'sods_work', 10) - before, BigInt(budget));
            assert.equal(wasmWord(exports, 'sods_register', 1), counter - 1n);
            assert.equal(wasmWord(exports, 'sods_loop_request'), 0n);
            cutState = arch();
            for (let i = 0; i < 2; i++) {
              assert.equal(run(0), 0);
              assert.equal(wasmWord(exports, 'sods_loop_request'), 0n);
              assert.deepEqual(arch(), cutState, 'zero budget neither consumes the receipt nor charges work');
            }
          }
          return stop;
        }
        // Keep the first ordinary bound lap visible to the fixture.
        return run(1);
      }
      const limit = grants[cuts];
      if (!grant || limit === undefined || live !== 2n) {
        return run(grant);
      }
      const budget = Math.min(grant, limit);
      const before = wasmWord(exports, 'sods_work', 0);
      const scalar = cuts < singleSteps ? reference : undefined;
      const checkContext = () => {
        assert(scalar);
        const {gpr, pc, rflags, fsBase, mxcsr, xmm} = scalar.context();
        const words = [...gpr, pc, rflags, fsBase, BigInt(mxcsr), ...xmm];
        assert.deepEqual(Array.from({length: 52}, (_, i) =>
          BigInt.asUintN(64, wasmWord(exports, 'sods_context_word', i))), words);
        assert.equal(wasmWord(exports, 'sods_work', 10), scalar.executionUnits());
      };
      if (scalar) {
        const gap = before - scalar.executionUnits();
        assert(gap >= 0n);
        if (gap !== 0n) assert.equal(scalar.run(Number(gap)).code, 0);
        checkContext();
        assert.equal(scalar.run(budget).code, 0);
      }
      const stop = run(budget);
      if (scalar) {
        checkContext();
        observedCuts.add(wasmWord(exports, 'sods_pc'));
      }
      assert.equal(stop, 0, 'an interior cut stops only on the requested budget');
      assert.equal(wasmWord(exports, 'sods_work', 0) - before, BigInt(budget));
      assert(cursorPcs.has(wasmWord(exports, 'sods_pc')), 'resume remains in the joined loop');
      cuts++;
      return stop;
    }}};
  });

  let commonOutput: Buffer | undefined;
  for (const entry of ['warm_tail_first', 'warm_even_first']) {
    owner = undefined;
    cuts = 0;
    cutState = undefined;
    resumed = false;
    observedCuts.clear();
    const elf = Buffer.from(fixture.bytes);
    elf.writeBigUInt64LE(pc(entry), 24); // ELF64 e_entry; the code bytes and PCs do not change.
    const file = join(directory, entry);
    await writeFile(file, elf, {mode: 0o700});
    const native = spawnSync(file, [], {timeout: 3000});
    assert.ifError(native.error);
    assert.equal(native.status, 37);
    assert.equal(native.stderr.length, 0);
    commonOutput ??= native.stdout;
    assert.deepEqual(native.stdout, commonOutput, 'both launch orders have the same native registers and RFLAGS');

    const inputs = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
    reference = undefined;
    if (closingCut && generation === 2n) {
      reference = makeReference(module, () => assert.fail('interior cuts never reach output'));
      reference.load(elf);
      reference.start(inputs);
    }
    const writes: Buffer[] = [];
    const exit = await launch(elf, (fd, bytes) => {
      assert.equal(fd, 1);
      writes.push(Buffer.from(bytes));
      return bytes.length;
    }, inputs);
    assert.equal(exit, native.status);
    assert.deepEqual(writes, [native.stdout]);
    const actual = owner;
    assert(actual, 'the SDK executed a genuine Direct owner');
    assert.equal(wasmWord(actual, 'sods_work', 0), retired);
    assert.equal(wasmWord(actual, 'sods_work', 10), retired);
    assert.deepEqual(heads.map(name => wasmWord(actual, 'sods_entry_generation', pc(name))),
      [generation, 1n, 1n, 1n], entry);
    assert.equal(cuts, generation === 2n ? grants.length : 0);
    if (closingCut) {
      assert(resumed && cutState, 'fixture reached the exact closing edge and resumed');
      if (generation === 2n) assert.deepEqual(observedCuts, cursorPcs, 'every interior PC has a scalar-checked cut');
    }
    if (generation === 2n) {
      assert(wasmWord(actual, 'sods_work', 8) < BigInt(laps), 'the loop does not invoke a plan for every lap');
    }
  }
}

function program(laps: number): string {
  return `
warm_tail_first:
    xor %eax,%eax
    mov $3,%ebx
    mov $1,%ecx
    lea a_even(%rip),%r15
    lea tail(%rip),%r11
    jmp *%r11
a_even:
    mov $1,%ecx
    lea warm_odd(%rip),%r15
    lea even(%rip),%r11
    jmp *%r11
warm_even_first:
    xor %eax,%eax
    mov $3,%ebx
    mov $1,%ecx
    lea b_tail(%rip),%r15
    lea even(%rip),%r11
    jmp *%r11
b_tail:
    mov $1,%ecx
    lea warm_odd(%rip),%r15
    lea tail(%rip),%r11
    jmp *%r11
warm_odd:
    mov $1,%ecx
    lea enter(%rip),%r15
    lea odd(%rip),%r11
    jmp *%r11
enter:
    mov $17,%eax
    mov $3,%ebx
    mov $${laps},%ecx
    lea done(%rip),%r15
    lea root(%rip),%r11
    jmp *%r11
.p2align 5
root:
    test $1,%eax
choose:
    jz even
odd:
    add %ebx,%eax
odd_back:
    jmp tail
.p2align 5
even:
    add $1,%eax
tail:
    dec %ecx
close:
    jnz root
    jmp *%r15
done:
    pushfq
    push %rcx
    push %rbx
    push %rax
    mov $32,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
`;
}
