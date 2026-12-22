import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {openMapped} from '../../sods/src/sdk/userspace.ts';
import {assemble, guest} from '../../sods/test/elf-fixture.mjs';
import {captureExecutableSource, Description, FdTable, mountTarget, Vfs} from '../files.ts';
import {waitStaticMappedFiles} from '../mapped-files.ts';
import {MappedTaskStops} from '../kernel/exec/mapped-task-stop.ts';
import {mappedSpace} from '../../sods/test/runtime/mapped-support.ts';
import {compilerBytes} from './package-compiler.mjs';

const compiler = new WebAssembly.Module(compilerBytes(process.env.SODS_WASM));
const program = assemble(guest(`
  mov $79,%eax; lea buffer(%rip),%rdi; mov $256,%esi; syscall
  cmp $6,%eax; jl fail
  lea -6(%rdi,%rax),%rsi; mov $5,%edx; call write
  mov $257,%eax; mov $-100,%edi; lea relative(%rip),%rsi; xor %edx,%edx; syscall
  test %eax,%eax; js fail; mov %eax,%edi
  xor %eax,%eax; lea buffer(%rip),%rsi; mov $8,%edx; syscall
  cmp $8,%eax; jne fail
  mov $8,%edx; call write
  mov $96,%ecx; xor %r8d,%r8d
  work: add %ecx,%r8d; dec %ecx; jnz work
  cmp $4656,%r8d; jne fail
  xor %eax,%eax; xor %edi,%edi; lea buffer(%rip),%rsi; mov $4,%edx; syscall
  cmp $4,%eax; jne fail
  mov $4,%edx; call write
  mov $37,%edi; mov $60,%eax; syscall
  fail: mov $91,%edi; mov $60,%eax; syscall
  write: mov $1,%eax; mov $1,%edi; syscall; cmp %edx,%eax; jne fail; ret
  .section .rodata
  relative: .asciz "data"
  .bss
  .balign 16
  buffer: .space 256`));
const writer = assemble(guest(`
  mov $40000,%ecx; lea sample(%rip),%r10; xor %r8d,%r8d
  accumulate: add (%r10),%r8; dec %ecx; jnz accumulate
  mov $1,%eax; mov $1,%edi; lea msg(%rip),%rsi; mov $4,%edx; syscall
  mov $37,%edi; mov $60,%eax; syscall
  .section .rodata
  sample: .quad 1
  msg: .ascii "done"`));
const waiting = assemble(guest(`
  mov $7,%eax; xor %edi,%edi; xor %esi,%esi; mov $-1,%edx; syscall
  mov $1,%eax; mov $1,%edi; lea msg(%rip),%rsi; mov $4,%edx; syscall
  mov $60,%eax; xor %edi,%edi; syscall
  .section .rodata
  msg: .ascii "late"`));

function fileTask(t, elf, options = {}) {
  const vfs = new Vfs(), fds = new FdTable();
  vfs.mkdirp('/work');
  mountTarget(vfs).file('/work/tool', 0o755, elf.length, () => elf, 'test/tool');
  const inFile = vfs.writeFile('/input', 'tail'), outFile = vfs.writeFile('/output', '');
  const stdin = new Description('file', {node: inFile}), stdout = new Description('file', {node: outFile, flags: 1});
  fds.install(stdin, {fd: 0}); fds.install(stdout, {fd: 1});
  t.after(() => fds.letGo());
  const root = {vfs, mnt: vfs.mount.space, fds, path: './tool', cwd: '/work', argv: ['./tool'],
    source: captureExecutableSource(vfs, '/work/tool', {origin: 'test/tool', size: elf.length})};
  return {vfs, stdin, stdout, input: {...root, ...options}};
}

test('a real mapped task processes ordinary relative paths and descriptors across paid cuts', async t => {
  const root = mkdtempSync(join(tmpdir(), 'sods-task-native-')), cwd = join(root, 'work');
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(cwd); writeFileSync(join(cwd, 'data'), 'relative');
  const native = spawnSync(program.file, [], {cwd, input: 'tail', env: {}, timeout: 5000});
  assert.ifError(native.error); assert.equal(native.signal, null);
  assert.equal(native.status, 37); assert.equal(native.stdout.toString(), '/workrelativetail');
  const {vfs, stdin, stdout, input} = fileTask(t, program.elf, {budget: 5});
  vfs.writeFile('/work/data', 'relative');
  vfs.writeFile('/data', 'not cwd!');
  const cpu = await openMapped(compiler), seen = {timeslice: 0, 'need-code': 0, syscall: 0, exit: 0};
  function observe(stop) {
    seen[stop.kind]++;
    if (stop.kind === 'exit') return stop;
    if (stop.kind === 'need-code') return {...stop, async prepare(){
      const ready=await stop.prepare();
      return {...ready,run:(...args)=>observe(ready.run(...args))};
    }};
    return {...stop, resume: (...args) => observe(stop.resume(...args)),
      ...(stop.kind === 'syscall' && {exit: code => observe(stop.exit(code))})};
  }
  assert.equal(await waitStaticMappedFiles((space, initial) => observe(cpu(space, initial)), input), native.status << 8);
  assert.deepEqual(Buffer.from(vfs.readFile('/output')), native.stdout);
  assert.equal(stdin.offset, 4); assert.equal(stdout.offset, native.stdout.length);
  assert.equal(stdin.refs, 1); assert.equal(stdout.refs, 1);
  assert.ok(seen.timeslice >= 2); assert.ok(seen.syscall >= 6);
  assert.equal(seen.exit, 1);
});

test('cancelling a parked compiler turn keeps the backing until the actual reply and cannot bind or run', {timeout: 5000}, async t => {
  const cancelled = new AbortController(), reason = new Error('the task owner cancelled');
  const {vfs, stdin, stdout, input} = fileTask(t, writer.elf, {signal: cancelled.signal});
  const cpu = await openMapped(compiler), entered = Promise.withResolvers(), release = Promise.withResolvers();
  // Small modules may be compiled synchronously. Delay delivery of the
  // actual reply at the task boundary, independent of the host compiler.
  function hold(stop) {
    if (stop.kind === 'timeslice') return {...stop, resume: () => hold(stop.resume())};
    if (stop.kind !== 'need-code') return stop;
    return {...stop, async prepare() {
      const reply = stop.prepare();
      entered.resolve();
      try { return await reply; }
      finally { await release.promise; }
    }};
  }
  let settled = false;
  const running = waitStaticMappedFiles((space, initial) => hold(cpu(space, initial)), input);
  const stopped = running.then(status => {settled = true; return {status};}, error => {settled = true; return {error};});
  try {
    await Promise.race([entered.promise, stopped.then(outcome => {
      throw new Error('Mapped task ended before reaching native code supply', {cause: outcome});
    })]);
    assert.equal(stdin.refs, 2); assert.equal(stdout.refs, 2);
    cancelled.abort(reason);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(settled, false, 'the actual outstanding turn still owns the process');
    assert.equal(stdout.refs, 2); assert.equal(stdout.offset, 0);
    assert.equal(cpu.cacheStats().links, 0);
  } finally { release.resolve(); }
  assert.deepEqual(await stopped, {error: reason});
  assert.equal(stdin.refs, 1); assert.equal(stdout.refs, 1);
  assert.equal(cpu.cacheStats().links, 0, 'a reply after revocation must not install a binding');
  assert.equal(vfs.readFile('/output').length, 0);
});

test('cancellation after preparation retires only the ready code and does not install it', {timeout: 5000}, async t => {
  const cancelled = new AbortController(), reason = new Error('cancel after compilation');
  const {vfs, stdout, input} = fileTask(t, writer.elf, {signal: cancelled.signal});
  const cpu = await openMapped(compiler);
  let handoffs = 0, retired = 0, advanced = 0;
  function watch(stop) {
    if (stop.kind === 'timeslice') return {...stop,resume:()=>watch(stop.resume())};
    if (stop.kind !== 'need-code') return stop;
    return {...stop, async prepare() {
      const ready = await stop.prepare();
      handoffs++;
      assert.equal(ready.units,stop.units);
      assert.equal(stdout.refs, 2);
      assert.equal(cpu.cacheStats().compilations,1);
      assert.equal(cpu.cacheStats().links,0);
      cancelled.abort(reason);
      return {...ready, discard(){retired++;ready.discard();},
        run(){advanced++;throw new Error('cancelled code was granted execution');}};
    }};
  }
  await assert.rejects(waitStaticMappedFiles((space,initial)=>watch(cpu(space,initial)),input), cause=>cause===reason);
  assert.equal(handoffs,1); assert.equal(retired,1); assert.equal(advanced,0);
  assert.equal(cpu.cacheStats().links,0); assert.equal(stdout.refs,1); assert.equal(vfs.readFile('/output').length,0);
});

test('foreign or spent ready code cannot bind to another task or retire its successor', {timeout:5000}, async () => {
  const cpu=await openMapped(compiler);
  function create() {
    const {space,entry,stack}=mappedSpace(writer.elf);
    return new MappedTaskStops(cpu,space,{entry,stack,budget:8192},()=>{});
  }
  async function prepare(task) {
    let stop=task.start();
    for(let i=0;i<32 && stop.kind==='timeslice';++i)stop=task.next(stop);
    assert.equal(stop.kind,'need-code');
    return task.supply(stop);
  }
  const a=create(), b=create();
  try {
    const first=await prepare(a),second=await prepare(b);
    assert.equal(cpu.cacheStats().links,0);
    assert.throws(()=>a.nextCode(second),/does not own/);
    assert.throws(()=>b.retire(first),/does not own/);
    const next=a.nextCode(first);
    assert.equal(next.kind,'timeslice');
    assert.equal(cpu.cacheStats().links,1);
    assert.throws(()=>a.nextCode(first),/does not own/);
    assert.throws(()=>b.nextCode(first),/does not own/);
    assert.equal(b.nextCode(second).kind,'timeslice');
    assert.equal(cpu.cacheStats().links,2);
  } finally {a.retire();b.retire();}
});

test('cancellation after an actual code grant retires its exact successor', {timeout:5000}, async t => {
  const cancelled=new AbortController(),reason=new Error('cancel at next cut');
  const {vfs,stdout,input}=fileTask(t,writer.elf,{signal:cancelled.signal});
  const cpu=await openMapped(compiler);
  let retired=0,grants=0,advanced=0;
  function watch(stop) {
    if(stop.kind==='timeslice')return {...stop,resume:()=>watch(stop.resume())};
    if(stop.kind!=='need-code')return stop;
    return {...stop,async prepare(){
      const ready=await stop.prepare();
      return {...ready,run(...args){
        const next=ready.run(...args);grants++;
        assert.equal(next.kind,'timeslice');assert.equal(cpu.cacheStats().links,1);
        cancelled.abort(reason);
        return {...next,discard(){retired++;next.discard();},
          resume(){advanced++;throw new Error('cancelled successor was resumed');}};
      }};
    }};
  }
  await assert.rejects(waitStaticMappedFiles((space,initial)=>watch(cpu(space,initial)),input),cause=>cause===reason);
  assert.equal(grants,1);assert.equal(retired,1);assert.equal(advanced,0);
  assert.equal(stdout.refs,1);assert.equal(vfs.readFile('/output').length,0);
});

test('cancelling an indefinite ordinary poll wakes the parked service without resuming it', {timeout: 5000}, async t => {
  const cancelled = new AbortController(), reason = new Error('cancel a waiting process');
  const {vfs,stdout,input}=fileTask(t,waiting.elf,{signal:cancelled.signal});
  const cpu=await openMapped(compiler), arrived=Promise.withResolvers();
  let replies=0, discards=0;
  const observe=(space,initial)=>{
    const stop=cpu(space,initial);
    assert.equal(stop.kind,'syscall');assert.equal(stop.number,7n);
    arrived.resolve();
    return {...stop, resume(...args){replies++;return stop.resume(...args);},
      discard(){discards++;stop.discard();}};
  };
  const running=waitStaticMappedFiles(observe,input);
  const completed=running.then(status=>({status}),error=>({error}));
  await Promise.race([arrived.promise, completed.then(outcome=>{
    throw new Error('Mapped task ended before entering poll',{cause:outcome});
  })]);
  assert.equal(stdout.refs,2);
  cancelled.abort(reason);
  assert.deepEqual(await completed,{error:reason});
  assert.equal(replies,0);assert.equal(discards,1);assert.equal(stdout.refs,1);
  assert.equal(vfs.readFile('/output').length,0);
});
