// Support matrix for static ELF translation. These are not full-system
// boot results. Each supported input/host pair has repository evidence;
// unverified, unimplemented and excluded pairs carry distinct reasons.

/** An instruction set: a program's (its input), or a machine's (where it runs). */
export type Isa = 'x86-64' | 'arm64' | 'riscv64';
/** Where it runs: a host system, a browser's page, a Worker, or no system at all. */
export type Where = 'linux' | 'macos' | 'windows' | 'browser' | 'worker' | 'bare';

export const ISAS: readonly Isa[] = ['x86-64', 'arm64', 'riscv64'];
export const WHERES: readonly Where[] = ['linux', 'macos', 'windows', 'browser', 'worker', 'bare'];

export type State =
  | {is: 'verified'; by: string}
  | {is: 'unverified'; why: string}
  | {is: 'unimplemented'; needs: string}
  | {is: 'excluded'; why: string};

/** The checks that run translated programs: a file each, of this repository. */
const NODE = 'ricebox/tslinux/test/programs/run.sh', PAGE = 'why/test/app/linux.spec.ts';

/** How far a program for `input` is from running on a machine of `runs`, on `where`. */
export function target(input: Isa, runs: Isa, where: Where): State {
  // What no work changes comes first: it is not owed.
  if (runs === 'riscv64' && where === 'macos') return {is: 'excluded', why: 'macOS runs on no RISC-V machine'};
  if (runs === 'riscv64' && where === 'windows') return {is: 'excluded', why: 'Windows is released for no RISC-V machine'};
  if (input !== 'x86-64') return {is: 'unimplemented', needs: `a translator for ${input} programs: src/ reads x86-64 (elf.rs refuses another machine's)`};
  if (where === 'bare') return {is: 'unimplemented', needs: 'a host with no system under it: host.ts answers for a page, a Worker and node'};
  const engine = where === 'browser' || where === 'worker' ? 'a browser' : 'node';
  if (runs !== 'x86-64') return {is: 'unverified', why: `the same WebAssembly under ${engine} there; no check runs on ${runs}`};
  if (where === 'linux') return {is: 'verified', by: NODE};
  if (where === 'browser' || where === 'worker') return {is: 'verified', by: PAGE};
  return {is: 'unverified', why: `the same WebAssembly under node there (host.ts asks node, not the system); no check runs on ${where}`};
}

/** Every combination with its state: 54 rows, input first. */
export function targets(): {input: Isa; runs: Isa; where: Where; state: State}[] {
  return ISAS.flatMap((input) => ISAS.flatMap((runs) => WHERES.map((where) => ({input, runs, where, state: target(input, runs, where)}))));
}

// Kernel-less process and syscall support belongs to TSLinux. These lists
// describe the Muk and Prompt integration, not supported CPU instruction sets.
/** A required Muk syscall that is absent or refused by the kernel-less route. */
export interface CallOwed { nr: number; name: string; how: 'absent' | 'refused'; needs: string }
export const CALLS_OWED: readonly CallOwed[] = [];

/** Where a box or a terminal is made by something that is not muk or prompt: what does it, and what ends that. None is. */
export interface Branch { what: string; by: string; needs: string }
export const BRANCHES: readonly Branch[] = [];

/** Everything owed before nothing is: each row that is not verified or excluded, each call, each branch. */
export function owed(): string[] {
  return [
    ...targets().filter(({state}) => state.is === 'unverified' || state.is === 'unimplemented')
      .map(({input, runs, where, state}) => `${input} on ${runs}, ${where}: ${said(state)}`),
    ...CALLS_OWED.map((c) => `muk asks ${c.name} (${c.nr}), ${c.how} here: ${c.needs}`),
    ...BRANCHES.map((b) => `${b.what} is made by ${b.by}: ${b.needs}`),
  ];
}

/** Ownership summary when no alternative box or terminal implementation is listed. */
const NONE = 'No box and no terminal is made by anything but muk and prompt.';

/** Format the implementation ownership report for the command line. */
export function owedTable(): string {
  const calls = CALLS_OWED.length ? ['| Call muk makes | Here | What it needs |', '| --- | --- | --- |', ...CALLS_OWED.map((c) => `| ${c.name} (${c.nr}) | ${c.how} | ${c.needs} |`), ''] : [];
  if (!BRANCHES.length) return [...calls, NONE].join('\n');
  return [...calls, '| What is made | By, today | What ends that |', '| --- | --- | --- |',
    ...BRANCHES.map((b) => `| ${b.what} | ${b.by} | ${b.needs} |`)].join('\n');
}

const said = (s: State): string => s.is === 'verified' ? `verified: \`${s.by}\`` : s.is === 'unimplemented' ? `unimplemented: ${s.needs}` : `${s.is}: ${s.why}`;

/** Group hosts with identical support evidence under each input and machine. */
export function table(): string {
  const lines = ['| Input | Runs on | Where | State |', '| --- | --- | --- | --- |'];
  for (const input of ISAS) for (const runs of ISAS) {
    const groups = new Map<string, Where[]>();
    for (const where of WHERES) { const s = said(target(input, runs, where)); groups.set(s, [...groups.get(s) ?? [], where]); }
    for (const [state, wheres] of groups) lines.push(`| ${input} | ${runs} | ${wheres.join(', ')} | ${state} |`);
  }
  return lines.join('\n');
}

// node targets.ts          the table of what runs where
// node targets.ts --one    the calls owed and the branches
// node targets.ts --owed   everything owed, a line each; it ends 1 while anything is (what a release that may owe
//                          nothing is held to: why/build/release.sh, for ricebox's own line)
if (typeof process !== 'undefined' && process.argv[1]?.endsWith('/targets.ts')) {
  if (process.argv.includes('--owed')) {
    const list = owed();
    for (const line of list) console.log(line);
    if (list.length) { console.error(`sods: ${list.length} owed: nothing is released on these terms until none is`); process.exit(1); }
  } else console.log(process.argv.includes('--one') ? owedTable() : table());
}
