/** Native Linux ELF assembly/linking only; importing it selects no Sods engine. */
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after} from 'node:test';

const directory = mkdtempSync(join(tmpdir(), "sods-elf-"));
after(() => rmSync(directory, { recursive: true, force: true }));
let serial = 0;

export function assemble(contents, script, linkFlags = []) {
  const file = join(directory, String(++serial));
  writeFileSync(file + ".s", contents);
  execFileSync("as", ["--64", "-o", file + ".o", file + ".s"]);
  if (script) writeFileSync(file + ".ld", script);
  execFileSync("ld", ["-m", "elf_x86_64", "--build-id=none",
    ...linkFlags, ...(script ? ["-T", file + ".ld"] : []), "-o", file, file + ".o"]);
  return { file, elf: readFileSync(file) };
}
export function guest(body, data = "") {
  return ".global _start\n.text\n_start:\n" + body + "\n ud2\n" + data + "\n";
}
