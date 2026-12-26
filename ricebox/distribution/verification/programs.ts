// Which programs of a root the browser's Prompt can run: each one (every executable under /usr/bin, /usr/sbin and
// /usr/libexec, BusyBox's applets by their links) is run once with `--version` in a box in the machine a page runs
// (../deployment/guest.ts, here in Node, the root read from its packs), and once in the same box on this computer's
// kernel, and the two are compared. One muk makes both boxes of one config.json (`bundle` below: its own /, /dev,
// /proc, /tmp and /root, no network but its loopback, root of a user namespace of its own).
//
//   runs     the same exit status and output as native (or, as native, no end).
//            Probes with an explicit result must succeed on both.
//   not yet  an expected result is missing, the two differ, or muk could not run the probe.
//
// A program that cannot run yet still ships: this says which, and why.
//
//   node ricebox/distribution/verification/programs.ts WEB ROOT_DIR [--out FILE.md] [--json FILE] [--jobs N] [--only REGEX] [--work-only] [--seconds N]
//
// WEB is the web root (why/app/public/webroot) with its machine, in its index or beside it (../build/machine.ts);
// ROOT_DIR is the same root unpacked. --work-only --only REGEX chooses work by its name rather than commands by path.
import {spawn} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {distributionTree, startGuest} from '../deployment/guest.ts';
import {openDistribution} from '../deployment/local.ts';
import type {Index} from '../format/manifest.ts';
import {BOX} from '../runtime/guest-box.ts';

/** What one program run in a box in the machine says: its wait status, its output, and how long it took. */
export interface Ran { status: number | null; stdout: string; stderr: string; error: string | null; ms: number }
export interface Asked { web: string; path: string; args: string[]; env?: string[] }

/** What a userns root may do in a box here: what a container is given by default, less the making of devices. */
const CAPS = ['CHOWN', 'DAC_OVERRIDE', 'FSETID', 'FOWNER', 'NET_RAW', 'SETGID', 'SETUID', 'SETFCAP', 'SETPCAP', 'NET_BIND_SERVICE', 'SYS_CHROOT', 'KILL', 'AUDIT_WRITE'].map((c) => `CAP_${c}`);
/**
 * A box of the root at `root` for one program: the config.json `muk run` is given, the same on both kernels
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
interface Row { name: string; what: string; verdict: 'runs' | 'not yet'; why: string; native: Exit; machine: Exit; ms: number | null; nativeMs: number; first: string }
interface Finished { code: number | null; signal: NodeJS.Signals | null; stdout: string; stderr: string; timedOut: boolean }
interface Observed { status: Exit; stdout: string; stderr: string; error?: string | null }

const exitOf = (status: number): Exit => status & 0x7f ? `signal ${status & 0x7f}` : status >> 8;

/** Some probes assert a concrete outcome, not parity with an already broken native reference. */
export function expectedFailure(expected: string, native: Observed, machine: Observed): string {
  const failed = (place: string, result: Observed): string => {
    if (result.status === 0 && !result.error && result.stdout === expected) return '';
    const what = typeof result.status === 'number' ? `exit ${result.status}` : result.status ?? 'no observed exit';
    const said = result.error || result.stderr.split('\n').find(line => line.trim());
    return `${place} ${what}${result.stdout !== expected ? ', missing expected output' : ''}${said ? `: ${said.slice(0, 160)}` : ''}`;
  };
  return [failed('native', native), failed('machine', machine)].filter(Boolean).join('; ');
}

const ENV = ['HOME=/root', 'PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', 'LANG=C.UTF-8', 'TERM=dumb'];


/** One program in its box in the machine, in this process. */
export async function runInMachine({web, path, args, env = ENV}: Asked): Promise<Ran> {
  const opened = openDistribution(web);
  try {
    const machine = opened.machine(), root = distributionTree(opened);
    root.put(`${BOX}/muk`, machine.muk, 0o755);
    root.put(`${BOX}/config.json`, new TextEncoder().encode(bundle('/', [path, ...args], env)));
    const said = [new Said(), new Said()] as const;
    const guest = await startGuest(machine, root, {output: bytes => said[0].add(bytes), errors: bytes => said[1].add(bytes)});
    await guest.ready();
    const started = performance.now();
    let status: number | null = null, error: string | null = null;
    try {
      const ended = guest.run({argv: [`${BOX}/muk`, 'run', '--lend', '/', '--ids', '0-0', '-b', BOX, 'box'], terminal: false});
      guest.end();
      status = await ended;
    } catch (e) { error = e instanceof Error ? e.message.split('\n')[0] ?? '' : String(e); }
    const ms = Math.round(performance.now() - started);
    await guest.close();
    return {status, stdout: said[0].text, stderr: said[1].text, error, ms};
  } finally { opened.close(); }
}
/** The first megabyte of what a program says: what is compared, of one that writes on and on. */
class Said {
  text = '';
  readonly #decoder = new TextDecoder();
  add(bytes: Uint8Array): void { if (this.text.length < 1 << 20) this.text += this.#decoder.decode(bytes, {stream: true}); }
}

/** The muk of the web root's machine as a file, for the box on this computer. */
export function machineMuk(web: string): {file: string; done: () => void} {
  const opened = openDistribution(web), dir = mkdtempSync(join(tmpdir(), 'webroot-muk-')), file = join(dir, 'muk');
  try { writeFileSync(file, opened.machine().muk, {mode: 0o755}); }
  finally { opened.close(); }
  return {file, done: () => rmSync(dir, {recursive: true, force: true})};
}

/**
 * The same box on this computer's kernel: `muk run` of the bundle written in a directory of its own, the root lent
 * by its place. (Run by root, the one user of the host's its root is mapped onto is lent too; one who is not root
 * is lent itself by the kernel.)
 */
export function nativeBox(muk: string, rootDir: string, argv: string[], env: string[]): {cmd: string; argv: string[]; done: () => void} {
  const dir = mkdtempSync(join(tmpdir(), 'webroot-box-')), root = resolve(rootDir), uid = process.getuid?.() ?? 0, gid = process.getgid?.() ?? 0;
  writeFileSync(join(dir, 'config.json'), bundle(root, argv, env, uid, gid));
  return {cmd: muk, argv: ['run', '--lend', root, ...(uid === 0 ? ['--ids', '0-0'] : []), '-b', dir, 'box'], done: () => rmSync(dir, {recursive: true, force: true})};
}

/** Run `cmd` with a time limit: {code, signal, stdout, stderr, timedOut}. */
function run(cmd: string, argv: string[], {seconds, env}: {seconds: number; env: NodeJS.ProcessEnv}): Promise<Finished> {
  return new Promise((resolve) => {
    const p = spawn(cmd, argv, {stdio: ['ignore', 'pipe', 'pipe'], env});
    const out: Buffer[] = [], err: Buffer[] = [];
    let outBytes = 0, errBytes = 0, timedOut = false;
    p.stdout.on('data', (b: Buffer) => { outBytes += b.length; if (outBytes < 16 << 20) out.push(b); });
    p.stderr.on('data', (b: Buffer) => { errBytes += b.length; if (errBytes < 16 << 20) err.push(b); });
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
  const workOnly = args.includes('--work-only') && args.splice(args.indexOf('--work-only'), 1);
  const [web, rootDir] = args;
  if (!web || !rootDir) { console.error('usage: programs.ts WEB ROOT_DIR [--out FILE.md] [--json FILE] [--jobs N] [--only REGEX] [--work-only] [--seconds N]'); process.exit(2); }
  const w = openDistribution(web);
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
  const muk = machineMuk(web);
  const rows = await compare(list.map((p) => ({name: p.path, what: p.type, path: p.path, args: ['--version']})), {web, rootDir, jobs, seconds, muk: muk.file});
  // Work a person does in a Prompt, each a line of sh, compared the same way: what --version cannot show (fork, pipes, signals, threads).
  const selected = match ? (workOnly ? WORK.filter(([name]) => match.test(name)) : []) : WORK;
  const work = await compare(selected.map(([name, line, expected]) => ({name, what: line, path: '/usr/bin/sh', args: ['-c', line], expected})),
    {web, rootDir, jobs, seconds: seconds * 4, muk: muk.file});
  muk.done();
  const tally = (rs: Row[], v: Row['verdict']) => rs.filter((r) => r.verdict === v).length;
  const about = w.about ? `why ${w.about.version} (sha256 ${w.about.sha256})` : `${w.index.name} ${w.index.version} (a root of packs of before)`;
  const cell = (t: unknown) => String(t).replace(/\|/g, '\\|').replace(/`/g, "'").replace(/\n/g, ' ');
  const md = [
    `# Which programs of the root the browser's Prompt runs`,
    '',
    `${about}. Each program is run in a box in the machine a page runs (in Node, the root read from its packs) and in the same box natively, each made by the same muk of the same config.json, and the two are compared. Made by \`node ricebox/distribution/verification/programs.ts\`.`,
    '',
    `- **runs**: the same exit and output as native, or both did not end; probes with an expected result must actually produce it on both backends`,
    `- **not yet**: an expected result is missing, the backends differ, or muk could not run the probe`,
    '',
    `## Work, a line of sh each (${work.length}): ${tally(work, 'runs')} run, ${tally(work, 'not yet')} not yet`,
    '',
    '| Work | Line | Under muk | Why | Native exit | Machine exit | ms | Says |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
    ...work.map((r) => `| ${r.name} | \`${cell(r.what)}\` | ${r.verdict} | ${cell(r.why)} | ${r.native} | ${r.machine} | ${r.ms ?? ''} | ${cell(r.first)} |`),
    '',
    `## Every program, \`--version\` (${rows.length}): ${tally(rows, 'runs')} run, ${tally(rows, 'not yet')} not yet`,
    '',
    '| Program | What | Under muk | Why | Native exit | Machine exit | ms | Says |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
    ...rows.map((r) => `| \`${r.name}\` | ${r.what} | ${r.verdict} | ${cell(r.why)} | ${r.native} | ${r.machine} | ${r.ms ?? ''} | ${cell(r.first)} |`),
    '',
  ].join('\n');
  if (outMd) writeFileSync(outMd, md);
  if (outJson) writeFileSync(outJson, JSON.stringify({programs: rows, work}, null, 2));
  console.log(`${rows.length} programs: ${tally(rows, 'runs')} run as native, ${tally(rows, 'not yet')} not yet`);
  if (work.length) {
    console.log(`${work.length} lines of work: ${tally(work, 'runs')} run as native, ${tally(work, 'not yet')} not yet`);
    // How long each took, natively and in the machine (the program's own work: not Node or the machine starting).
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
 * Programs whose output describes the machine they run on (its memory, its processor, its processes): the machine and the
 * sandbox here are different ones, so what they say is compared by its form, each line of the one as each line
 * of the other is made: the same header, the same labels, every process line a process line.
 */
const SHAPES: Record<string, (out: string) => string[]> = {
  // (what this processor has, last)
  '/usr/bin/rg': (out) => out.split('\n').filter((l) => !l.startsWith('simd(runtime)')),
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
async function compare(items: Item[], {web, rootDir, jobs, seconds, muk}:
  {web: string; rootDir: string; jobs: number; seconds: number; muk: string}): Promise<Row[]> {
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
      const asked: Asked = {web, path: p.path, args: p.args};
      const box = await run(process.execPath, [fileURLToPath(import.meta.url), '--child', JSON.stringify(asked)], {seconds, env: process.env});
      let x: Ran | null = null;
      try { x = JSON.parse(box.stdout); } catch { /* ended without saying: killed, or the machine stopped */ }
      const nativeStatus = native.timedOut ? 'no end' : native.signal ? `signal ${native.signal}` : native.code;
      const machine = box.timedOut ? 'no end' : x?.status == null ? null : exitOf(x.status);
      const required = p.expected === undefined ? '' : expectedFailure(p.expected,
        {...native, status: nativeStatus},
        {status: machine, stdout: x?.stdout ?? '', stderr: x?.stderr ?? box.stderr, error: x?.error});
      let verdict: Row['verdict'], why = '';
      if (required) { verdict = 'not yet'; why = required; }
      else if (box.timedOut) {
        if (native.timedOut) verdict = 'runs';
        else { verdict = 'not yet'; why = `no end within ${seconds} s`; }
      }
      else if (!x) { verdict = 'not yet'; why = (box.stderr.split('\n').filter((l) => l && !l.startsWith('[')).pop() ?? 'the machine stopped').slice(0, 160); }
      else if (x.error) { verdict = 'not yet'; why = x.error.slice(0, 160); }
      else {
        const xs = exitOf(x.status ?? 0);
        // (what muk says here and did not say there: the box was not made, or not as it is there)
        const said = x.stderr.split('\n').find((l) => /^muk:/.test(l) && !native.stderr.split('\n').includes(l));
        if (said) { verdict = 'not yet'; why = said.slice(0, 160); }
        else if (xs === nativeStatus && (x.stdout === native.stdout || sameShape(p.path, x.stdout, native.stdout))) verdict = 'runs';
        else {
          verdict = 'not yet';
          why = `ends, differs: exit ${xs} (native ${nativeStatus})${x.stdout === native.stdout ? '' : `, says ${JSON.stringify(x.stdout.slice(0, 60))} (native ${JSON.stringify(native.stdout.slice(0, 60))})`}`;
          const err = x.stderr.split('\n').find((l) => l.trim());
          if (err) why += `; stderr ${JSON.stringify(err.slice(0, 100))}`;
        }
      }
      rows.push({name: p.name, what: p.what, verdict, why, native: nativeStatus, machine, ms: x?.ms ?? null, nativeMs: native.ms, first: ((x?.stdout || native.stdout).split('\n')[0] ?? '').slice(0, 80)});
      process.stderr.write(`${verdict.padEnd(14)} ${p.name}${why ? `  (${why})` : ''}\n`);
    }
  };
  await Promise.all(Array.from({length: jobs}, worker));
  return rows.sort((a, b) => (a.name < b.name ? -1 : 1));
}

// (Run as itself: what another script takes of it, the box and its maker, runs nothing.)
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv[2] === '--child') {
    process.stdout.write(JSON.stringify(await runInMachine(JSON.parse(process.argv[3]!))));
  }
  else await main();
}
