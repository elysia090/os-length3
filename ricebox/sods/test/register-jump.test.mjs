import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import {assemble, compare, guest, halt, translate, agrees} from "./native-oracle.mjs";

const end = `mov $37,%edi\n${halt}`;
const layout = base => `ENTRY(_start) PHDRS { code PT_LOAD FILEHDR PHDRS FLAGS(5); }
  SECTIONS { . = ${base} + SIZEOF_HEADERS; .text : { *(.text) } :code
  /DISCARD/ : { *(.note*) *(.comment*) } }`;

test("two proven register targets follow ordinary Wasm edges, with full-width guest addresses", async () => {
  for (const base of ["0x400000","0x100400000"]) {
    const f = assemble(guest(`lea first(%rip),%rax
      mov %rax,%r12
      add $32,%rsp
      cmp %r12,%rax
      jmp *%r12
    first:
      movabs $second,%r11
      jmp *%r11
    second: ${end}`), layout(base));
    const result = await compare(f);
    assert.equal(result.status, 37);
  }
});

test("a join cannot use a constant definition that its actual path bypassed", async () => {
  const make = alternate => assemble(guest(`movabs $${alternate},%r12
    mov (%rsp),%r15
    cmp $1,%r15
    je shared
    lea good(%rip),%r12
  shared: mov %r12,%r11
    jmp *%r11
  good: ${end}
  other: mov $73,%edi
    ${halt}`));
  const a = { argv:["app","fallthrough"], env:[] }, b = { argv:["app"], env:[] };
  for (const alt of ["good","other","good+0x100000000"]) {
    const f = make(alt);
    assert.equal(await agrees(f,a),37);
    assert.equal(await agrees(f,b),alt === "good" ? 37 : alt === "other" ? 73 : "SIGSEGV");
  }
});

test("zero extension and overwritten registers never resurrect an earlier target", async () => {
  const copy = base => assemble(guest(`lea dest(%rip),%r8
    mov %r8d,%r11d
    jmp *%r11
  dest: ${end}`),layout(base));
  assert.equal((await compare(copy("0x400000"))).status,37);
  const high = copy("0x100400000");
  const clobber = assemble(guest(`lea dest(%rip),%r8
    mov (%rsp),%r8
    jmp *%r8
  dest: ${end}`));
  for (const f of [high,clobber]) {
    assert.equal(spawnSync(f.file,[],{timeout:1000}).signal,"SIGSEGV");
    await assert.rejects(run(translate(f.elf).bytes,() => assert.fail("unexpected I/O")),
      WebAssembly.RuntimeError);
  }
});
