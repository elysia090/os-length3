// Which of why's programs the browser's Prompt can run today: each program
// of the root (every executable under /usr/bin, /usr/sbin and /usr/libexec,
// BusyBox's applets by their links) is run once with `--version` in a box on
// sods' Linux in node, the root mounted from why's packs as the browser mounts it
// (with its translations made ahead of time), and once in the same box on this
// machine's kernel, and the two are compared. The box is one, made by one maker:
// `muk run` (ricebox/muk) of the same config.json (`bundle` below: its own /,
// /dev, /proc, /tmp and /root, no network but its loopback, root of a user
// namespace of its own), the same C muk on Linux and, translated, on sods.
//
//   runs     the same exit status and output as native (or, as native, no end).
//            Probes with an explicit result must succeed on both backends.
//   not yet  an expected result is missing, the backends differ, or muk
//            could not run the probe. The two observed exits are kept apart.
//
// A program that cannot run yet still ships: this says which, and why, for
// the translator's work.
//
//   node ricebox/distribution/verification/programs.ts WEB ROOT_DIR [--out FILE.md] [--json FILE] [--jobs N] [--only REGEX] [--work-only] [--seconds N] [--fresh] [--warm] [--muk MUK]
//
// --fresh: this checkout's translator (ricebox/sods' wasm build), every program translated as it runs, not what WEB carries.
// --muk MUK: the native box maker (also used by earlier roots and --fresh); a published root uses its own indexed maker.
// --work-only --only REGEX: choose work by its name rather than choosing commands by their path.
// --warm: each line run once before the run timed, what it translated kept between runs as a browser keeps it (Cache
// Storage, keeper.ts): the time of a Prompt that ran its programs before, not of the first one.
//
// WEB is the web root (why/app/public/webroot; a root of packs of before is read
// too), ROOT_DIR the same root unpacked (for the native run). The translator
// is why's own (its index names it), else ricebox/sods' wasm build.
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {canRunApart} from '../../sods/runtime/host.ts';
import type {Kernel} from '../../sods/runtime/linux.ts';
import {buildMuk} from '../build/muk-artifact.ts';
import {openDistribution} from '../deployment/local.ts';
import type {Index} from '../format/manifest.ts';
import type {PublishedReport} from './published-observation.ts';

/** What one program run under muk says: its wait status, its output, and how long it took. */
interface Ran { status: number | null; stdout: string; stderr: string; error: string | null; ms: number; publishedAot?: PublishedReport }
/** `muk` is the native maker for earlier roots or explicit fresh diagnostics. A published release names its own maker. */
export interface Asked { web: string; path: string; args: string[]; translator: string; fresh: boolean; kept: string | null; env?: string[]; muk?: string; reportPublishedAot?: boolean }

/** What a userns root may do in a box here: what a container is given by default, less the making of devices. */
const CAPS = ['CHOWN', 'DAC_OVERRIDE', 'FSETID', 'FOWNER', 'NET_RAW', 'SETGID', 'SETUID', 'SETFCAP', 'SETPCAP', 'NET_BIND_SERVICE', 'SYS_CHROOT', 'KILL', 'AUDIT_WRITE'].map((c) => `CAP_${c}`);
/**
 * A box of the root at `root` for one program: the config.json `muk run` is given, the same on Linux and on sods
 * (but for where the root is, and which of the host's users its root is). As a Prompt's: the root read-only, its
 * own /dev and terminals, /proc of its own processes, /tmp and /root empty and its own, no network but loopback.
 */
export function bundle(root: string, argv: string[], env: string[], uid = 0, gid = 0): string {
  const tmpfs = (at: string, mode: string) => ({destination: at, type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'nodev', `mode=${mode}`]});
  return JSON.stringify({
    ociVersion: '1.0.2',
    process: {args: argv, env, cwd: '/root', capabilities: {bounding: CAPS, effective: CAPS, permitted: CAPS}, noNewPrivileges: true},
    root: {path: root, readonly: true},
    mounts: [
      {destination: '/proc', type: 'proc', source: 'proc'},
      {destination: '/dev', type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'strictatime', 'mode=755', 'size=65536k']},
      {destination: '/dev/pts', type: 'devpts', source: 'devpts', options: ['nosuid', 'noexec', 'newinstance', 'ptmxmode=0666', 'mode=0620']},
      tmpfs('/tmp', '1777'), tmpfs('/root', '700'),
    ],
    linux: {
      namespaces: ['pid', 'network', 'ipc', 'uts', 'mount', 'user'].map((type) => ({type})),
      uidMappings: [{containerID: 0, hostID: uid, size: 1}], gidMappings: [{containerID: 0, hostID: gid, size: 1}],
    },
  });
}
/** One thing compared: a program's --version, or a line of sh. */
interface Item { name: string; what: string; path: string; args: string[]; expected?: string }
type Exit = number | string | null;
interface Row { name: string; what: string; verdict: 'runs' | 'not yet'; why: string; native: Exit; translated: Exit; ms: number | null; nativeMs: number; first: string }
interface Finished { code: number | null; signal: NodeJS.Signals | null; stdout: string; stderr: string; timedOut: boolean }
interface Observed { status: Exit; stdout: string; stderr: string; error?: string | null }

const exitOf = (status: number): Exit => status & 0x7f ? `signal ${status & 0x7f}` : status >> 8;

/** Some probes assert a concrete outcome, not parity with an already broken native reference. */
export function expectedFailure(expected: string, native: Observed, translated: Observed): string {
  const failed = (place: string, result: Observed): string => {
    if (result.status === 0 && !result.error && result.stdout === expected) return '';
    const what = typeof result.status === 'number' ? `exit ${result.status}` : result.status ?? 'no observed exit';
    const said = result.error || result.stderr.split('\n').find(line => line.trim());
    return `${place} ${what}${result.stdout !== expected ? ', missing expected output' : ''}${said ? `: ${said.slice(0, 160)}` : ''}`;
  };
  return [failed('native', native), failed('translated', translated)].filter(Boolean).join('; ');
}

const ENV = ['HOME=/root', 'PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', 'LANG=C.UTF-8', 'TERM=dumb'];


/**
 * Translations kept in `dir` as a browser keeps them (sods' translate.ts: 'L3T1' and 'L3M1', each sealed with
 * its SHA-256), for a kernel's keeper: {kept, save(kernel)}, save writing what the kernel translated since.
 */
async function keptIn(dir: string) {
  const {mkdirSync, readdirSync, renameSync, rmSync} = await import('node:fs');
  const {createHash} = await import('node:crypto');
  const {packMain, packMore} = await import('../../sods/runtime/translate.ts');
  mkdirSync(dir, {recursive: true});
  const url = (name: string) => new URL(name, `file://${dir}/`).href;
  // keeper.ts reads through the Cache Storage API (its match alone): here, the files.
  const files = {open: async () => ({match: async (u: string) => { try { return new Response(readFileSync(new URL(u))); } catch { return undefined; } }})};
  globalThis.caches ??= files as unknown as CacheStorage;
  const at: Record<string, {main: string; more: string | null}> = {};
  for (const f of readdirSync(dir)) {
    const name = /^(.+)\.wasm$/.exec(f)?.[1];
    if (name) at[name] = {main: url(f), more: existsSync(`${dir}/${name}.more`) ? url(`${name}.more`) : null};
  }
  const sealed = (body: Buffer) => Buffer.concat([body, createHash('sha256').update(body).digest()]);
  // Written whole, then named: lines run side by side read what another keeps.
  const put = (name: string, body: Buffer) => { const tmp = `${dir}/.${name}.${process.pid}`; writeFileSync(tmp, sealed(body)); renameSync(tmp, `${dir}/${name}`); };
  const save = (kernel: Kernel) => {
    // What a run reached later is gathered before it is kept, as a browser does once its Prompt is idle: the next run
    // reads one module, not one for each part reached.
    for (const [node, e] of kernel.images) if (!e.kept && e.image.origin) kernel.consolidateIfDue(node, e, true);
    for (const e of kernel.images.values()) {
      const im = e.image;
      if (!im.origin || e.kept) continue;
      if (im.wasm) {
        put(`${im.origin}.wasm`, Buffer.concat(packMain(im.wasm, im.segments ?? null)));
        // What was kept of code reached later went with the translation it was made from.
        if (!im.extras.length) rmSync(`${dir}/${im.origin}.more`, {force: true});
      }
      if (im.extras.length > (im.wasm ? 0 : im.told ?? 0)) put(`${im.origin}.more`, Buffer.concat(packMore(im.extras)));
    }
  };
  return {kept: {cache: 'webroot', at}, save};
}

/** One program in its box on sods' Linux, in this process: prints {status, stdout, stderr, error?, ms} as JSON. */
async function child(request: Asked) {
  const w = openDistribution(request.web);
  try { await runChild(w, request); }
  finally { w.close(); }
}

async function runChild(w: ReturnType<typeof openDistribution>, {path, args, translator, fresh, kept: keptDir, env = ENV, muk, reportPublishedAot = false}: Asked) {
  const {RemoteKernel, keeper, linux, preparedLinux, provide} = await import('../../sods/runtime/linux.ts');
  const {loadTranslator} = await import('../../sods/runtime/translate.ts');
  const {prepareTree} = await import('../runtime/prepared-tree.ts');
  const sealed = !fresh && !!w.index.execution;
  if (sealed && keptDir) throw new Error('Published execution does not accept retained translations');
  const store = keptDir ? await keptIn(keptDir) : null;
  // --fresh: this checkout's translator, translating everything as it runs (what the next why will be).
  const translate = await loadTranslator(w.index.translator && !fresh ? w.blob(w.index.translator) : readFileSync(translator));
  let kernel: Kernel | null = null;
  const wake = () => { if (kernel instanceof RemoteKernel) kernel.kick(); };
  const released = sealed ? await (await import('./published-local.ts')).localPublished(w, !process.env.SODS_INLINE && canRunApart(), wake, reportPublishedAot) : null;
  try {
    const {vfs} = released ?? prepareTree({muk: muk ? readFileSync(muk) : null, root: {index: w.index, reading: {
      range: (pack, at, len) => { const b = Buffer.alloc(len); w.readRange(pack, at, len, b); return new Uint8Array(b); },
      decode(bytes, size) {
        const decoded = w.unzstd(bytes, size);
        return new Uint8Array(decoded.buffer, decoded.byteOffset, decoded.byteLength);
      },
      sha256: (b) => new Uint8Array(createHash('sha256').update(b).digest()),
    }}});
    // The child realm owns this root across the run, like the browser Worker.
    // As the page gives them: each program translated ahead of time, with its bytes, in the root's file (each of its names).
    const ready = (fresh || sealed ? [] : w.index.translations ?? []).map((t) => {
      const f = w.index.files.find((x) => x.path === t.path);
      provide(vfs, {path: t.path, bytes: new Uint8Array(w.blob(t.elf)), mode: f?.mode ?? 0o755, root: true});
      return {path: t.path, wasm: new Uint8Array(w.blob(t.wasm))};
    });
    // What muk is told to make, beside the root; the selected release owns the maker.
    vfs.writeFile('/run/box/config.json', bundle('/', [path, ...args], env));
    const run = ['/run/box/muk', 'run', '--lend', '/', '--ids', '0-0', '-b', '/run/box', 'box'];
    let stdout = '', stderr = '';
    const dec = new TextDecoder();
    // The keeper wakes a kernel whose threads run apart; one that takes turns here looks again on its own (below).
    const kept = store ? keeper(store.kept, wake) : null;
    const options = {vfs, console: {
      interactive: false,
      // A program that writes on and on is cut at a megabyte: what it said first is what is compared.
      write: (fd: number, b: Uint8Array) => {
        if (fd === 2) { if (stderr.length < 1 << 20) stderr += dec.decode(b, {stream: true}); }
        else if (stdout.length < 1 << 20) stdout += dec.decode(b, {stream: true});
      },
      read: () => new Uint8Array(0),
      ready: () => true,
    }};
    // As a cross-origin isolated page runs it: each thread in a Worker of its own (SODS_INLINE=1: all in turn here).
    const k = kernel = released
      ? preparedLinux({...options, x87: translate.module, published: released.published, executables: released.executables,
        workspaceExec: {privateTmpMaker: released.privateTmpMaker, publishedSources: released.publishedSources, compiler: translate}}).kernel
      : linux({...options, translate, keeper: kept});
    // As the kernel runs them (its memory shared, where threads run apart).
    for (const r of ready) { const {wasm, segments} = k.prepare(r.wasm); k.prebuilt(vfs.file(r.path), new WebAssembly.Module(wasm), segments); }
    const t = performance.now();
    let status: number | null = null, error: string | null = null;
    try {
      if (k instanceof RemoteKernel) status = await k.spawn(run[0], run, [], '/');
      // As spawn runs it, and also waiting out a kept translation being read.
      else {
        k.start(run[0], run, [], '/');
        for (;;) {
          const r = k.pump();
          if (!r.waiting) { status = r.status ?? null; break; }
          const until = r.until;
          if (until !== undefined) await new Promise((go) => setTimeout(go, Math.max(0, until - performance.now())));
          else if (released?.published.reading() || kept?.reading()) await new Promise((go) => setTimeout(go, 1));
          else throw new Error('process waits for input that will never come');
        }
      }
    } catch (e) { error = e instanceof Error ? e.message.split('\n')[0] ?? '' : String(e); }
    const ms = Math.round(performance.now() - t);
    store?.save(k);
    const ran: Ran = {status, stdout, stderr, error, ms};
    if (released?.observation) {
      function* admitted() { for (const {image} of k.images.values()) yield image.module; }
      ran.publishedAot = released.observation.report(error !== null ? 'runner-error' : status !== null ? 'wait-status' : 'no-status', admitted(), k.images.size);
    }
    process.stdout.write(JSON.stringify(ran));
  } finally { released?.published.close(); }
}

/**
 * The same box on this machine's kernel: `muk run` of the bundle written in a directory of its own, the root lent
 * by its place. (Run by root, the one user of the host's its root is mapped onto is lent too; one who is not root
 * is lent itself by the kernel.)
 */
export function nativeBox(muk: string, rootDir: string, argv: string[], env: string[]): {cmd: string; argv: string[]; done: () => void} {
  const dir = mkdtempSync(join(tmpdir(), 'webroot-box-')), root = resolve(rootDir), uid = process.getuid?.() ?? 0, gid = process.getgid?.() ?? 0;
  writeFileSync(join(dir, 'config.json'), bundle(root, argv, env, uid, gid));
  return {cmd: muk, argv: ['run', '--lend', root, ...(uid === 0 ? ['--ids', '0-0'] : []), '-b', dir, 'box'], done: () => rmSync(dir, {recursive: true, force: true})};
}

/** muk for this machine, made of this tree's source (ricebox/distribution/build/muk-artifact.ts), unless one is given (--muk). */
export const builtMuk = (): string => buildMuk();

/** Run `cmd` with a time limit: {code, signal, stdout, stderr, timedOut}. */
function run(cmd: string, argv: string[], {seconds, env}: {seconds: number; env: NodeJS.ProcessEnv}): Promise<Finished> {
  return new Promise((resolve) => {
    const p = spawn(cmd, argv, {stdio: ['ignore', 'pipe', 'pipe'], env});
    const out: Buffer[] = [], err: Buffer[] = [];
    let outBytes = 0, errBytes = 0, timedOut = false;
    p.stdout.on('data', (b: Buffer) => { outBytes += b.length; if (outBytes < 16 << 20) out.push(b); });
    // A trace of every system call can be long: what matters is kept (the calls that are not there).
    p.stderr.on('data', (b: Buffer) => { errBytes += b.length; if (errBytes < 64 << 20) err.push(b); });
    const timer = setTimeout(() => { timedOut = true; p.kill('SIGKILL'); }, seconds * 1000);
    p.on('close', (code, signal) => { clearTimeout(timer); resolve({code, signal, stdout: Buffer.concat(out).subarray(0, 1 << 20).toString('utf8'), stderr: Buffer.concat(err).toString('latin1'), timedOut}); });
  });
}

/** The programs: every executable regular file under /usr/bin, /usr/sbin, /usr/libexec, and the links in /usr/bin and /usr/sbin to one. */
function programs(index: Index): {path: string; file: string; kind: 'link' | null}[] {
  const files = new Map(index.files.map((f) => [f.path, f]));
  const links = new Map(index.links.map((l) => [l.path, l.target]));
  const resolve = (path: string, depth = 0): string | null => {
    if (depth > 8) return null;
    if (files.has(path)) return path;
    // A link in a path (/bin is usr/bin): resolved part by part.
    const parts = path.split('/').filter(Boolean);
    for (let k = 1; k <= parts.length; k++) {
      const head = `/${parts.slice(0, k).join('/')}`;
      const t = links.get(head);
      if (t !== undefined) {
        const base = `/${parts.slice(0, k - 1).join('/')}`;
        const to = t.startsWith('/') ? t : `${base === '/' ? '' : base}/${t}`;
        const norm: string[] = [];
        for (const p of `${to}/${parts.slice(k).join('/')}`.split('/')) { if (!p || p === '.') continue; if (p === '..') norm.pop(); else norm.push(p); }
        return resolve(`/${norm.join('/')}`, depth + 1);
      }
    }
    return null;
  };
  const out: {path: string; file: string; kind: 'link' | null}[] = [];
  for (const f of index.files) {
    if (!/^\/usr\/(bin|sbin|libexec)\//.test(f.path) || !(f.mode & 0o111)) continue;
    out.push({path: f.path, file: f.path, kind: null});
  }
  for (const l of index.links) {
    if (!/^\/usr\/s?bin\/[^/]+$/.test(l.path)) continue;
    const file = resolve(l.path);
    if (file && (files.get(file)?.mode ?? 0) & 0o111) out.push({path: l.path, file, kind: 'link'});
  }
  return out.sort((a, b) => (a.path < b.path ? -1 : 1));
}

async function main() {
  const args = process.argv.slice(2);
  const flag = (name: string, d: string | null = null) => { const i = args.indexOf(name); if (i < 0) return d; const v = args[i + 1] ?? d; args.splice(i, 2); return v; };
  const outMd = flag('--out'), outJson = flag('--json'), jobs = Number(flag('--jobs', '4')), only = flag('--only'), seconds = Number(flag('--seconds', '30'));
  const muk = flag('--muk') ?? builtMuk();
  const workOnly = args.includes('--work-only') && args.splice(args.indexOf('--work-only'), 1);
  const fresh = args.includes('--fresh') && !!args.splice(args.indexOf('--fresh'), 1);
  const warm = args.includes('--warm') && !!args.splice(args.indexOf('--warm'), 1);
  const kept = warm ? mkdtempSync('/tmp/webroot-kept-') : null;
  const [web, rootDir] = args;
  if (!web || !rootDir) { console.error('usage: programs.ts WEB ROOT_DIR [--out FILE.md] [--json FILE] [--jobs N] [--only REGEX] [--work-only] [--seconds N] [--fresh] [--warm] [--muk MUK]'); process.exit(2); }
  const w = openDistribution(web);
  const translator = new URL('../../sods/target/wasm32-unknown-unknown/release/sods.wasm', import.meta.url).pathname;
  if (!w.index.translator && !existsSync(translator)) throw new Error(`no translator: why names none, and ${translator} is not built`);
  // What each file is, by its first bytes (ELF, a script and its interpreter).
  const head = (path: string) => { const f = w.index.files.find((x) => x.path === path); return f ? w.read(f).subarray(0, 128) : Buffer.alloc(0); };
  const what = (path: string) => {
    const b = head(path);
    if (b[0] === 0x7f && b.subarray(1, 4).toString('latin1') === 'ELF') return 'ELF';
    if (b[0] === 0x23 && b[1] === 0x21) return `script (${(b.toString('latin1').slice(2).split('\n')[0] ?? '').trim().split(/\s+/)[0]})`;
    return 'data';
  };
  const match = only ? new RegExp(only) : null;
  let list = workOnly ? [] : programs(w.index).map((p) => ({...p, type: p.kind === 'link' ? `link to ${p.file}` : what(p.file)}));
  if (match) list = list.filter((p) => match.test(p.path));
  w.close();
  const rows = await compare(list.map((p) => ({name: p.path, what: p.type, path: p.path, args: ['--version']})), {web, rootDir, translator, jobs, seconds, fresh, kept, muk});
  // Work a person does in a Prompt, each a line of sh, compared the same way: what --version cannot show (fork, pipes, signals, threads).
  const selected = match ? (workOnly ? WORK.filter(([name]) => match.test(name)) : []) : WORK;
  const work = await compare(selected.map(([name, line, expected]) => ({name, what: line, path: '/usr/bin/sh', args: ['-c', line], expected})),
    {web, rootDir, translator, jobs, seconds: seconds * 4, fresh, kept, muk});
  const tally = (rs: Row[], v: Row['verdict']) => rs.filter((r) => r.verdict === v).length;
  const about = w.about ? `why ${w.about.version} (sha256 ${w.about.sha256})` : `${w.index.name} ${w.index.version} (a root of packs of before)`;
  const cell = (t: unknown) => String(t).replace(/\|/g, '\\|').replace(/`/g, "'").replace(/\n/g, ' ');
  const md = [
    `# Which programs of why the browser's Prompt runs`,
    '',
    `${about}. Each program is run in a box on sods' Linux in node (the root mounted from why's packs as the browser mounts it, with its translations made ahead of time) and in the same box natively, each made by the same muk of the same config.json (its own /, /dev, /proc, as a Prompt on the device has it), and the two are compared. Made by \`node ricebox/distribution/verification/programs.ts\`.`,
    '',
    `- **runs**: the same exit and output as native, or both did not end; probes with an expected result must actually produce it on both backends`,
    `- **not yet**: an expected result is missing, the backends differ, or muk could not run the probe`,
    '',
    `## Work, a line of sh each (${work.length}): ${tally(work, 'runs')} run, ${tally(work, 'not yet')} not yet`,
    '',
    '| Work | Line | Under muk | Why | Native exit | Translated exit | ms | Says |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
    ...work.map((r) => `| ${r.name} | \`${cell(r.what)}\` | ${r.verdict} | ${cell(r.why)} | ${r.native} | ${r.translated} | ${r.ms ?? ''} | ${cell(r.first)} |`),
    '',
    `## Every program, \`--version\` (${rows.length}): ${tally(rows, 'runs')} run, ${tally(rows, 'not yet')} not yet`,
    '',
    '| Program | What | Under muk | Why | Native exit | Translated exit | ms | Says |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
    ...rows.map((r) => `| \`${r.name}\` | ${r.what} | ${r.verdict} | ${cell(r.why)} | ${r.native} | ${r.translated} | ${r.ms ?? ''} | ${cell(r.first)} |`),
    '',
  ].join('\n');
  if (outMd) writeFileSync(outMd, md);
  if (outJson) writeFileSync(outJson, JSON.stringify({programs: rows, work}, null, 2));
  console.log(`${rows.length} programs: ${tally(rows, 'runs')} run as native, ${tally(rows, 'not yet')} not yet`);
  if (work.length) {
    console.log(`${work.length} lines of work: ${tally(work, 'runs')} run as native, ${tally(work, 'not yet')} not yet`);
    // How long each took, natively and in the browser's kernel (its own work: the program, not node starting).
    const timed = work.flatMap((w) => (w.verdict === 'runs' && w.ms && w.nativeMs ? [{...w, ms: w.ms}] : []));
    for (const w of timed) console.log(`  ${String(w.nativeMs).padStart(6)} ms native  ${String(w.ms).padStart(6)} ms box  ${(w.ms / w.nativeMs).toFixed(2).padStart(6)}x  ${w.name}`);
    const geo = Math.exp(timed.reduce((a, w) => a + Math.log(w.ms / w.nativeMs), 0) / Math.max(1, timed.length));
    if (timed.length) console.log(`  geometric mean ${geo.toFixed(2)}x over ${timed.length}`);
  }
}

// The distribution is the only source of the default config. Certificate generation and a TLS
// exchange are separate evidence; a missing config or an empty response cannot pass by matching.
const CERTIFICATE = `cd /tmp && {
  unset OPENSSL_CONF
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=localhost -keyout k.pem -out c.pem -days 1 &&
  openssl x509 -in c.pem -noout -subject -nameopt RFC2253
}`;
const SUBJECT = 'subject=CN=localhost\n';
const TLS = `${CERTIFICATE} && {
  openssl s_server -quiet -accept 127.0.0.1:4433 -cert c.pem -key k.pem -www >server.log 2>&1 & s=$!
  trap 'kill "$s" 2>/dev/null || :; wait "$s" 2>/dev/null || :' EXIT
  for i in 1 2 3 4 5 6 7 8 9 10; do
    if curl -fksS --connect-timeout 1 --max-time 3 https://127.0.0.1:4433/ >response 2>client.log &&
       grep -q Protocol response; then
      printf 'TLS handshake\\n'
      exit 0
    fi
    [ "$i" = 10 ] || sleep 1
  done
  printf 'TLS loopback returned no session page\\n' >&2
  cat client.log server.log >&2
  exit 1
}`;

/** Lines of sh a Prompt runs, each named: what --version does not reach. */
const WORK: [name: string, line: string, expected?: string][] = [
  ['pipeline', "printf 'b\\na\\nb\\n' | sort | uniq -c"],
  ['text tools', "echo 'a,b,c' | sed s/b/x/ | awk -F, '{print $2}' | tr a-z A-Z"],
  ['grep -r', "mkdir -p /tmp/g && echo needle > /tmp/g/f && grep -rn needle /tmp/g"],
  ['find and xargs', "mkdir -p /tmp/d/e && touch /tmp/d/e/x && find /tmp/d -type f | xargs ls"],
  ['a signal handler', "trap 'echo caught' USR1; kill -USR1 $$; echo after"],
  ['background job', "sleep 1 & wait; echo waited"],
  ['a pipe over 64 MiB', "dd if=/dev/zero bs=1000000 count=70 2>/dev/null | wc -c"],
  ['tar, gzip, xz, bzip2, zstd', "cd /tmp && echo x > f && tar -cf - f | gzip | gunzip | xz | unxz | bzip2 | bunzip2 | zstd -q | zstd -dq | tar -tf -"],
  ['sha256sum and openssl', "echo hi | sha256sum && echo hi | openssl dgst -sha256 -r"],
  ['curl file://', "echo hi > /tmp/c && curl -s file:///tmp/c"],
  ['git init, commit, log', "cd /tmp && git init -q r && cd r && git config user.email a@b && git config user.name a && echo hi > f && git add f && git commit -qm m && git log --oneline | wc -l"],
  ['git status', "cd /tmp && git init -q s && cd s && echo x > y && git status --short"],
  ['gcc', "cd /tmp && printf 'int main(void){return 42;}\\n' > a.c && gcc a.c -o a && ./a; echo $?"],
  ['make', "cd /tmp && printf 'all:\\n\\t@echo made\\n' > Makefile && make"],
  ['ssh-keygen', "ssh-keygen -q -t ed25519 -N '' -f /tmp/k && wc -l < /tmp/k.pub"],
  ['ssh-agent over a local socket', 'eval $(ssh-agent -s) >/dev/null && ssh-add -l; echo "list $?"; cd /tmp && ssh-keygen -q -t ed25519 -N "" -f k && ssh-add k 2>/dev/null; ssh-add -l | cut -d" " -f1,4; ssh-agent -k >/dev/null; echo done'],
  ['OpenSSL default certificate', CERTIFICATE, SUBJECT],
  ['a TLS server and its client over loopback', TLS, SUBJECT + 'TLS handshake\n'],
  ['what the network is: ip, ss, ping', "ip -4 -br addr; ip -br link; ss -lnt | wc -l; ping -c2 -q localhost | sed -n 4p"],
  ['nothing outside is reached', "curl -sS http://10.1.2.3/ 2>&1 | cut -d' ' -f1-7; curl -sS http://127.0.0.1:1/ 2>&1 | cut -d' ' -f1-7"],
  ['apk info', "apk info 2>/dev/null | wc -l"],
  ['why help', "why help | head -n 1"],
  ['nano --help', "nano --help | head -n 1"],
  // Work as heavy as a person's: threads, many processes, a parallel build, a history, floating point, signals and
  // timers, mmap, deep recursion, big pipelines, crypto, archives of many files.
  ['threads, mutexes, condition variables, atomics', `cd /tmp && cat > th.c <<'C'
#include <pthread.h>
#include <stdio.h>
#include <stdatomic.h>
static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t c = PTHREAD_COND_INITIALIZER;
static long total; static atomic_long fast; static int ready;
static void *work(void *a) { long n = (long)a, s = 0;
  pthread_mutex_lock(&m); while (!ready) pthread_cond_wait(&c, &m); pthread_mutex_unlock(&m);
  for (long i = 0; i < 200000; i++) { s += i % (n + 3); atomic_fetch_add(&fast, 1); }
  pthread_mutex_lock(&m); total += s; pthread_mutex_unlock(&m); return 0; }
int main(void) { pthread_t t[8]; for (long i = 0; i < 8; i++) pthread_create(&t[i], 0, work, (void *)i);
  pthread_mutex_lock(&m); ready = 1; pthread_cond_broadcast(&c); pthread_mutex_unlock(&m);
  for (int i = 0; i < 8; i++) pthread_join(t[i], 0); printf("%ld %ld\\n", total, (long)fast); return 0; }
C
gcc -O2 -pthread th.c -o th && ./th`],
  ['200 processes one after another', "i=0; while [ $i -lt 200 ]; do /usr/bin/true; i=$((i+1)); done; echo $i"],
  ['make -j4 over 8 files', `mkdir -p /tmp/mk && cd /tmp/mk && for k in 1 2 3 4 5 6 7 8; do printf 'int f%d(int x){int s=0;for(int i=0;i<x;i++)s+=i*%d%%7;return s;}\\n' $k $k > f$k.c; done
printf '#include <stdio.h>\\n' > main.c; for k in 1 2 3 4 5 6 7 8; do printf 'int f%d(int);\\n' $k >> main.c; done
printf 'int main(void){long s=0;' >> main.c; for k in 1 2 3 4 5 6 7 8; do printf 's+=f%d(100000);' $k >> main.c; done; printf 'printf("%%ld\\\\n",s);return 0;}\\n' >> main.c
printf 'OBJ=main.o f1.o f2.o f3.o f4.o f5.o f6.o f7.o f8.o\\nall: p\\np: $(OBJ)\\n\\tcc -o p $(OBJ)\\n%%.o: %%.c\\n\\tcc -O2 -c $<\\n' > Makefile
make -s -j4 && ./p`],
  ['git: 60 commits, a branch, a merge', `cd /tmp && git init -q h && cd h && git config user.email a@b && git config user.name a
i=0; while [ $i -lt 60 ]; do echo $i >> f; git add f; git commit -qm "c$i"; i=$((i+1)); done
git checkout -qb side && echo side > g && git add g && git commit -qm side && git checkout -q - && echo main >> f && git commit -qam main
git merge -q --no-edit side && git log --oneline | wc -l && git diff HEAD~3 --stat | tail -n 1`],
  ['floating point through libm', `cd /tmp && printf '#include <stdio.h>\\n#include <math.h>\\nint main(void){double s=0;for(int i=1;i<200000;i++)s+=sin(i)*cos(i/3.0)+sqrt(i)/log(i+1.0);printf("%%.6f\\\\n",s);return 0;}\\n' > fp.c && gcc -O2 fp.c -o fp -lm && ./fp`],
  ['SIGALRM, setitimer and setjmp', `cd /tmp && cat > al.c <<'C'
#include <signal.h>
#include <setjmp.h>
#include <stdio.h>
#include <sys/time.h>
static sigjmp_buf j; static volatile int n;
static void tick(int s) { (void)s; if (++n == 5) siglongjmp(j, 1); }
int main(void) { signal(SIGALRM, tick); struct itimerval t = {{0, 2000}, {0, 2000}}; setitimer(ITIMER_REAL, &t, 0);
  if (!sigsetjmp(j, 1)) for (;;) ; printf("ticks %d\\n", n); return 0; }
C
gcc -O2 al.c -o al && ./al`],
  ['mmap a file, write through it, read it back', `cd /tmp && cat > mm.c <<'C'
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>
int main(void) { int fd = open("mm.dat", O_RDWR | O_CREAT | O_TRUNC, 0644); ftruncate(fd, 1 << 20);
  unsigned char *p = mmap(0, 1 << 20, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
  for (int i = 0; i < 1 << 20; i++) p[i] = i * 7; msync(p, 1 << 20, MS_SYNC); munmap(p, 1 << 20);
  unsigned char b[4096]; long s = 0; lseek(fd, 0, SEEK_SET); ssize_t r; while ((r = read(fd, b, sizeof b)) > 0) for (int i = 0; i < r; i++) s += b[i];
  printf("%ld\\n", s); return 0; }
C
gcc -O2 mm.c -o mm && ./mm`],
  ['recursion 100000 deep', `cd /tmp && printf '#include <stdio.h>\\nstatic long d(long n){volatile char pad[32];pad[0]=n;return n?d(n-1)+pad[0]%%3:0;}\\nint main(void){printf("%%ld\\\\n",d(100000));return 0;}\\n' > rc.c && gcc -O0 rc.c -o rc && ./rc`],
  ['sort, uniq and awk over 200000 lines', "seq 1 200000 | awk '{print $1 % 997}' | sort -n | uniq -c | sort -rn | head -n 3 | awk '{s+=$1} END {print s}'"],
  ['openssl AES, deterministic', "dd if=/dev/zero bs=1000 count=1000 2>/dev/null | openssl enc -aes-256-cbc -K 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f -iv 0f0e0d0c0b0a09080706050403020100 | sha256sum | cut -c1-16"],
  ['tar and gzip of 400 files', "mkdir -p /tmp/tz && cd /tmp/tz && i=0; while [ $i -lt 400 ]; do echo $i > f$i; i=$((i+1)); done; tar -cf - . | gzip | gunzip | tar -tf - | wc -l"],
];

/**
 * Programs whose output describes the machine they run on (its memory, its processes): the browser's kernel and the
 * sandbox here are different machines, so what they say is compared by its form, each line of the one as each line
 * of the other is made: the same header, the same labels, every process line a process line.
 */
const SHAPES: Record<string, (out: string) => string[]> = {
  '/usr/bin/free': (out) => out.split('\n').map((l) => l.trim().split(/\s+/)[0] ?? ''),
  '/usr/bin/ps': (out) => out.split('\n').filter(Boolean).map((l) => /^\s*PID\b/.test(l) ? l.trim() : /^\s*\d+ \S+\s+\d+ [RSDZTW]\s+\S/.test(l) ? 'a process' : l),
};
function sameShape(path: string, a: string, b: string): boolean {
  const shape = SHAPES[path];
  if (!shape) return false;
  const [x, y] = [shape(a), shape(b)];
  // The same lines, in kind: each process's line a process line, however many processes each machine has.
  const kinds = (v: string[]) => [...new Set(v)].sort().join('\n');
  return path === '/usr/bin/ps' ? kinds(x) === kinds(y) : x.join('\n') === y.join('\n');
}

/** Each of `items` ({name, what, path, args}) under muk and natively, `jobs` at a time: one row each. */
async function compare(items: Item[], {web, rootDir, translator, jobs, seconds, fresh, kept, muk}:
  {web: string; rootDir: string; translator: string; jobs: number; seconds: number; fresh: boolean; kept: string | null; muk: string}): Promise<Row[]> {
  const rows: Row[] = [];
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const p = items[next++];
      if (!p) break;
      // One after the other, so neither's time is the other's load.
      const started = performance.now();
      const there = nativeBox(muk, rootDir, [p.path, ...p.args], ENV);
      const native = {...await run(there.cmd, there.argv, {seconds, env: {}}), ms: Math.round(performance.now() - started)};
      there.done();
      const asked: Asked = {web, path: p.path, args: p.args, translator, fresh, kept, muk};
      const under = (env: NodeJS.ProcessEnv) => run(process.execPath, [fileURLToPath(import.meta.url), '--child', JSON.stringify(asked)], {seconds, env: {...process.env, ...env}});
      // Warm: run once first, keeping what it translates (a Prompt that ran it before).
      if (kept) await under({});
      // Timed as it runs; traced (every system call, which costs) only when it did not run, to say what it lacked.
      const box = await under({});
      let x: Ran | null = null;
      try { x = JSON.parse(box.stdout); } catch { /* ended without saying: killed, or the kernel threw */ }
      const nativeStatus = native.timedOut ? 'no end' : native.signal ? `signal ${native.signal}` : native.code;
      const translated = box.timedOut ? 'no end' : x?.status == null ? null : exitOf(x.status);
      const required = p.expected === undefined ? '' : expectedFailure(p.expected,
        {...native, status: nativeStatus},
        {status: translated, stdout: x?.stdout ?? '', stderr: x?.stderr ?? box.stderr, error: x?.error});
      let verdict: Row['verdict'], why = '';
      if (required) { verdict = 'not yet'; why = required; }
      else if (box.timedOut) {
        if (native.timedOut) verdict = 'runs';
        else { verdict = 'not yet'; why = `no end within ${seconds} s`; }
      }
      else if (!x) { verdict = 'not yet'; why = (box.stderr.split('\n').filter((l) => l && !l.startsWith('[')).pop() ?? 'the kernel stopped').slice(0, 160); }
      else if (x.error) { verdict = 'not yet'; why = x.error.slice(0, 160); }
      else {
        const xs = exitOf(x.status ?? 0);
        // (what sods says, or what muk says here and did not say there: the box was not made, or not as it is there)
        const said = x.stderr.split('\n').find((l) => /^sods:/.test(l) || (/^muk:/.test(l) && !native.stderr.split('\n').includes(l)));
        if (said) { verdict = 'not yet'; why = said.slice(0, 160); }
        else if (xs === nativeStatus && (x.stdout === native.stdout || sameShape(p.path, x.stdout, native.stdout))) verdict = 'runs';
        else {
          verdict = 'not yet';
          why = `ends, differs: exit ${xs} (native ${nativeStatus})${x.stdout === native.stdout ? '' : `, says ${JSON.stringify(x.stdout.slice(0, 60))} (native ${JSON.stringify(native.stdout.slice(0, 60))})`}`;
          const err = x.stderr.split('\n').find((l) => l.trim());
          if (err) why += `; stderr ${JSON.stringify(err.slice(0, 100))}`;
        }
      }
      if (verdict !== 'runs') {
        // The system calls muk has no answer for, by number, from a trace of a run again (a trace costs, so the run
        // timed has none).
        const trace = (await under({SODS_SYSCALLS: '1'})).stderr;
        const missing = [...trace.matchAll(/syscall (\d+) \(none\)/g)].map((m) => Number(m[1]));
        const enosys = [...trace.matchAll(/\] syscall (\d+)[^\n]*\n\[\d+\]   = -38\n/g)].map((m) => Number(m[1]));
        const calls = [...new Set([...missing, ...enosys])].sort((a, b) => a - b);
        if (calls.length) why += `${why ? '; ' : ''}ENOSYS: ${calls.join(' ')}`;
      }
      rows.push({name: p.name, what: p.what, verdict, why, native: nativeStatus, translated, ms: x?.ms ?? null, nativeMs: native.ms, first: ((x?.stdout || native.stdout).split('\n')[0] ?? '').slice(0, 80)});
      process.stderr.write(`${verdict.padEnd(14)} ${p.name}${why ? `  (${why})` : ''}\n`);
    }
  };
  await Promise.all(Array.from({length: jobs}, worker));
  return rows.sort((a, b) => (a.name < b.name ? -1 : 1));
}

// (Run as itself: what another script takes of it, the box and its maker, runs nothing.)
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv[2] === '--child') await child(JSON.parse(process.argv[3]));
  else await main();
}
