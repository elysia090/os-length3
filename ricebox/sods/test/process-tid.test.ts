import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { closeSync, openSync, readFileSync, writeFileSync } from "node:fs";
import test from "node:test";

interface Fixture {
  file: string;
  elf: Uint8Array<ArrayBuffer>;
}

interface NativeOracle {
  assemble(source: string, layout?: string): Fixture;
  compare(fixture: Fixture): Promise<{status: number; output: [Buffer[], Buffer[]]}>;
  guest(body: string, data?: string): string;
  halt: string;
  startWitness(api: WebAssembly.Exports, argc: number, envc: number, size: number): number;
  translate(elf: Uint8Array<ArrayBuffer>): {bytes: Uint8Array<ArrayBuffer>};
}

// These are the unchanged runtime modules used by the native witnesses. Check
// the boundary once and give the fixture and output interfaces precise types.
function checkOracle(api: unknown): asserts api is NativeOracle {
  assert(api !== null && typeof api === "object");
  for (const name of ["assemble", "compare", "guest", "startWitness", "translate"]) {
    assert.equal(typeof Reflect.get(api, name), "function", name);
  }
  assert.equal(typeof Reflect.get(api, "halt"), "string");
}

const oracle: unknown = await import(new URL("./native-oracle.mjs", import.meta.url).href);
checkOracle(oracle);
const {startWitness, assemble, compare, guest, halt, translate} = oracle;

const sdk: unknown = await import(new URL("../src/index.mjs", import.meta.url).href);
assert(sdk !== null && typeof sdk === "object" && "run" in sdk && typeof sdk.run === "function");
const runImage = sdk.run;
type Output = (fd: number, bytes: Uint8Array) => number;

async function run(bytes: Uint8Array<ArrayBuffer>, output: Output): Promise<number> {
  const status: unknown = await runImage(bytes, output);
  assert(typeof status === "number");
  return status;
}

function copyOutput(memory: WebAssembly.ExportValue, offset: number, length: number): Buffer {
  assert(memory instanceof WebAssembly.Memory);
  return Buffer.from(new Uint8Array(memory.buffer, offset >>> 0, length));
}

const set="movabs $0x1000000da,%rax; syscall"; // set_tid_address, low int nr
const get="movabs $0x100000028,%rdi; mov $157,%eax; syscall"; // PR_GET_TID_ADDRESS
const put=(name: string,count: number)=>`mov $1,%edi; lea ${name}(%rip),%rsi; mov $${count},%edx; mov $1,%eax; syscall`;
const exit37="mov $37,%edi; "+halt;
const words=(b: Buffer): bigint[]=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(8*i));
const poison=0xdead800000000123n, fault=BigInt.asUintN(64,-14n);

// Linux builds without CONFIG_CHECKPOINT_RESTORE return EINVAL even for
// a plain PR_GET_TID_ADDRESS with a writable destination. Probe that form
// independently of the high argument bits and fault cases tested below.
const nativeTidAddress=(()=>{
  const probe=assemble(guest(`mov $40,%edi; lea slot(%rip),%rsi; mov $157,%eax; syscall
    neg %eax; mov %eax,%edi; ${halt}`, ".data\nslot: .quad 0"));
  const n=spawnSync(probe.file,[],{timeout:1000});
  assert.ifError(n.error);
  if(n.status===22) return false;
  assert.equal(n.status,0);
  return true;
})();

// Always check the exact guest bytes, including on a host without GET.
async function tidOutput(f: Fixture) {
  if(nativeTidAddress) {
    const a=await compare(f);
    assert.equal(a.status,37);
    return Buffer.concat(a.output[0]);
  }
  const out: Buffer[]=[];
  assert.equal(await run(translate(f.elf).bytes,(fd,b)=>{
    assert.equal(fd,1); out.push(Buffer.from(b)); return b.length;
  }),37);
  return Buffer.concat(out);
}

test("sole task has a positive identity; registration replaces the whole pointer without dereferencing it",async()=>{
  const f=assemble(guest(`mov $39,%eax; syscall; mov %rax,%r12; test %rax,%rax; jle bad
    mov $186,%eax; syscall; sub %r12,%rax; mov %rax,out(%rip)
    lea out+8(%rip),%rsi; ${get}; mov %rax,out+16(%rip)
    movabs $0x${poison.toString(16)},%rdi; ${set}; sub %r12,%rax; mov %rax,out+24(%rip)
    lea out+32(%rip),%rsi; ${get}
    lea cell+1(%rip),%rdi; ${set}; sub %r12,%rax; mov %rax,out+40(%rip)
    lea out+48(%rip),%rsi; ${get}; lea cell+1(%rip),%r8; sub %r8,out+48(%rip)
    xor %edi,%edi; ${set}; sub %r12,%rax; mov %rax,out+56(%rip)
    lea out+64(%rip),%rsi; ${get}
    ${put("out",72)}; ${put("cell",8)}; ${exit37}; bad: mov $99,%edi; ${halt}`,
    ".data\nout: .fill 9,8,0x33333333\ncell: .quad 0x123456789abcdef0"));
  assert.deepEqual(words(await tidOutput(f)),[0n,0n,0n,0n,poison,0n,0n,0n,0n,0x123456789abcdef0n]);
  // Namespace-local numbers need not agree across Linux and the module.
  const raw=assemble(guest(`mov $186,%eax; syscall; mov %rax,out(%rip); ${put("out",8)}; ${exit37}`,
    ".data\nout: .quad 0"));
  const n=spawnSync(raw.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.status,37);
  assert.equal(n.stdout.readBigUInt64LE(),BigInt(n.pid));
  const chunks: Buffer[] = [];
  assert.equal(await run(translate(raw.elf).bytes,(_fd,b)=>{chunks.push(Buffer.from(b));return b.length;}),37);
  assert.equal(Buffer.concat(chunks).readBigUInt64LE(),1n);
});

test("PR_GET_TID_ADDRESS needs eight writable bytes; a failed GET preserves the registration and destination",async()=>{
  for(const [flags,len,ok] of [[6,7,false],[4,8,false],[6,8,true]] as const) {
    const layout=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(6); edge PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :text . = 0x402000; .data : { *(.data) } :data
      . = 0x${(0x404000-len).toString(16)}; .edge : { *(.edge) } :edge }`;
    const f=assemble(guest(`movabs $0x${poison.toString(16)},%rdi; ${set}
      lea edge(%rip),%rsi; ${get}; mov %rax,out(%rip)
      movabs $0x100000000,%rsi; ${get}; mov %rax,out+8(%rip)
      lea out+16(%rip),%rsi; ${get}; mov %rax,out+24(%rip)
      ${put("out",32)}; ${put("edge",len)}; ${exit37}`,
      `.data\nout: .zero 32\n.section .edge,"aw",@progbits\nedge: .fill ${len},1,0x52`),layout);
    const b=await tidOutput(f);
    assert.equal(b.length,32+len);
    assert.deepEqual(words(b.subarray(0,32)),[ok?0n:fault,fault,poison,0n]);
    if(ok) assert.equal(b.readBigUInt64LE(32),poison);
    else assert.deepEqual(b.subarray(32),Buffer.alloc(len,0x52));
  }
});

test("the registered pointer belongs only to its own instance, even across reentrant transport",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%r8; movzbl (%r8),%edi; ${set}
    ${put("mark",1)}; lea out(%rip),%rsi; ${get}; ${put("out",8)}; ${exit37}`,
    ".data\nmark: .byte 42\nout: .quad 0"));
  const m=await WebAssembly.compile(translate(f.elf).bytes);
  function launch(name: string,onMark: () => void) {
    const seen: Buffer[] = [];
    const e=new WebAssembly.Instance(m,{io:{write(_fd: number,off: number,len: number) {
      seen.push(copyOutput(e.memory, off, len));
      if(len===1)onMark(); return len;
    }}}).exports;
    assert(e.memory instanceof WebAssembly.Memory);
    assert(e.lengths instanceof WebAssembly.Global);
    assert(typeof e.strings === "function");
    const lengths: unknown = e.lengths.value;
    const strings: unknown = e.strings(2);
    assert(typeof lengths === "number" && typeof strings === "number");
    new DataView(e.memory.buffer).setUint32(lengths,1,true);
    new Uint8Array(e.memory.buffer)[strings]=name.charCodeAt(0);
    return {seen,start:()=>startWitness(e, 1,0,2)};
  }
  const b=launch("B",()=>{}),a=launch("A",()=>assert.equal(b.start(),37)); assert.equal(a.start(),37);
  for(const [name,process] of [["A",a],["B",b]] as const) {
    const n=spawnSync(f.file,[],{argv0:name,timeout:1000}); assert.ifError(n.error); assert.equal(n.status,37);
    const expected=Buffer.alloc(9);
    expected[0]=42;
    expected[1]=name.charCodeAt(0);
    assert.deepEqual(Buffer.concat(process.seen),expected);
    if(!nativeTidAddress) expected[1]=0; // The native destination remains untouched.
    assert.deepEqual(n.stdout,expected);
  }
});

test("a sole task writes the intact word and exits via either syscall",async()=>{
  const word = 0x51525354;
  for (const nr of [60, 231]) {
    const leave = `mov $37,%edi; mov $${nr},%eax; syscall`;
    // The external Linux observer owns the file independently; it is not a
    // second user of the exiting task's address space.
    const probe=assemble(guest(`xor %edi,%edi; mov $4096,%esi; mov $3,%edx; mov $1,%r10d;
      mov $3,%r8d; xor %r9d,%r9d; mov $9,%eax; syscall; test %rax,%rax; js bad
      movl $0x51525354,(%rax); mov %rax,%rdi; ${set}; ${leave}; bad: mov $99,%edi; ${halt}`));
    const path = probe.file + ".page";
    writeFileSync(path, Buffer.alloc(4096));
    const fd = openSync(path, "r+");
    try {
      const native = spawnSync(probe.file, [], {stdio:["ignore","pipe","pipe",fd], timeout:1000});
      assert.ifError(native.error);
      assert.equal(native.status, 37);
    } finally {
      closeSync(fd);
    }
    assert.equal(readFileSync(path).readUInt32LE(), word);

    const fixture = assemble(guest(`lea cell(%rip),%rdi; ${set}; ${put("cell",4)}; ${leave}`,
      ".data\ncell: .long 0x51525354"));
    const native = spawnSync(fixture.file, [], {timeout:1000});
    assert.ifError(native.error);
    assert.equal(native.status, 37);
    assert.equal(native.stdout.length, 4);
    assert.equal(native.stdout.readUInt32LE(), word);

    const output: Buffer[] = [];
    let owner: WebAssembly.Exports | undefined;
    const {instance} = await WebAssembly.instantiate(translate(fixture.elf).bytes, {
      io: {write(fd: number, offset: number, length: number) {
        assert.equal(fd, 1);
        assert.equal(length, 4);
        assert(owner);
        // Read only during the callback. The raw import's temporary staging
        // bytes are not a witness of post-exit guest memory. The Rust owner
        // checks the registered mapping across the actual exit separately.
        output.push(copyOutput(owner.memory, offset, length));
        return length;
      }},
    });
    owner = instance.exports;
    assert.equal(startWitness(owner, 1, 0, 1), 37);
    assert.deepEqual(output, [native.stdout]);
  }
});

test("a futex and the dumpable attribute of the only task answer as Linux does",async()=>{
  // [syscall, rdi, rsi, rdx, r10, r9]; a string is an address.
  const calls: [number, ...(number|string)[]][]=[
    [202,"cell",1,1],[202,"cell",129,1],[202,"cell+1",1,1],[202,8192,1,1],[202,8192,129,1],[202,"cell",257,1],
    [202,"cell",10,1,0,0],[202,"cell",10,1,0,1],[202,"cell",0,7],[202,"cell",128,7],[202,"cell",137,7,0,1],[202,"cell",9,7,0,0],
    [202,8192,0,7],[202,"cell",0,7,8192],[202,"cell",0,7,"late"],[202,"cell",0,7,"soon"],
    [157,3],[157,4,2],[157,4,0],[157,3],[157,4,1],[157,3]];
  const registers=["rdi","rsi","rdx","r10","r9"];
  const body=calls.map(([nr,...args],i)=>registers.map((r,j)=>{
    const v=args[j]??0;
    return typeof v==="string"?`lea ${v}(%rip),%${r}`:`mov $${v},%${r}`;
  }).join("; ")+`; mov $${nr},%eax; syscall; mov %rax,res+${8*i}(%rip)`).join("\n");
  const f=assemble(guest(`${body}; mov $1,%eax; mov $1,%edi; lea res(%rip),%rsi; mov $${8*calls.length},%edx; syscall; ${exit37}`,
    `.data\n.balign 8\ncell:.quad 5\nlate:.quad 0,1000000000\nsoon:.quad 1,0\nres:.zero ${8*calls.length}`));
  const native=spawnSync(f.file,[],{timeout:1000}),output: Buffer[]=[]; assert.ifError(native.error); assert.equal(native.status,37);
  assert.equal(await run(translate(f.elf).bytes,(_fd,bytes)=>{output.push(Buffer.from(bytes));return bytes.length;}),37);
  const values=(b: Buffer)=>calls.map((_,i)=>Number(b.readBigInt64LE(8*i)));
  assert.deepEqual(values(Buffer.concat(output)),values(native.stdout));
  // Nothing could ever wake this wait.
  const stuck=assemble(guest(`lea cell(%rip),%rdi; xor %esi,%esi; mov $5,%edx; xor %r10d,%r10d; mov $202,%eax; syscall; ${exit37}`,".data\ncell:.long 5"));
  await assert.rejects(run(translate(stuck.elf).bytes,()=>assert.fail("no transport")),WebAssembly.RuntimeError);
});

const identityElf=()=>assemble(guest(`mov $39,%eax; syscall; mov %rax,ids(%rip); mov $186,%eax; syscall; mov %rax,ids+8(%rip)
    movabs $0x10000006e,%rax; syscall; mov %rax,ids+16(%rip); ${put("ids",24)}; ${exit37}`,".data\nids:.zero 24"));

test("the sole guest has no visible parent, unlike an ordinary native child",async()=>{
  const f=identityElf(),child=spawnSync(f.file,[],{timeout:2000});
  assert.ifError(child.error);assert.equal(child.status,37);
  assert.deepEqual(words(child.stdout),[BigInt(child.pid),BigInt(child.pid),BigInt(process.pid)]);
  const seen: Buffer[] = [];assert.equal(await run(translate(f.elf).bytes,(_fd,b)=>{seen.push(Buffer.from(b));return b.length;}),37);
  assert.deepEqual(words(Buffer.concat(seen)),[1n,1n,0n]);

});

test("the same ELF under a real Linux PID-namespace init and Sods produces the same complete ID tuple",async(t)=>{
  const f=identityElf();
  // No privileges, mounts, or PID-namespace facilities are needed to use Sods.
  // When the Linux runner permits a private user/PID namespace, compare the *same ELF* as its actual init.
  const init=spawnSync("unshare",["--user","--map-root-user","--pid","--fork","--",f.file],{timeout:3000,env:{...process.env,LC_ALL:"C"}});
  const missingUnshare = init.error !== undefined && "code" in init.error && init.error.code === "ENOENT";
  if(missingUnshare || (init.status===1 && /Operation not permitted|Permission denied|No space left on device/.test(init.stderr.toString()))){
    t.skip("this Linux runner cannot create the real private PID-namespace init witness");return;
  }
  assert.ifError(init.error);assert.equal(init.status,37,init.stderr.toString());assert.deepEqual(words(init.stdout),[1n,1n,0n]);
  const seen: Buffer[] = [];assert.equal(await run(translate(f.elf).bytes,(_fd,b)=>{seen.push(Buffer.from(b));return b.length;}),37);
  assert.deepEqual(init.stdout,Buffer.concat(seen));
});
