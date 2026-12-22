# TSLinux

One launch chooses one owner of the Linux ABI. The instruction engine
does not decide this from the syscall number, the program's name or a
failed boot. See [execution ownership](../sods/src/ownership.md).

| Launch | CPU and instruction retirement | Linux ABI, processes, VFS and scheduling |
|---|---|---|
| TSLinux with Sods userspace | Sods dispatches x86 and yields a syscall ticket. The mapped interface can also delegate memory. | TSLinux owns the task, files, grants, signals and the reply. |
| Standalone Sods ELF | The same Sods CPU | The embedded process model handles its limited local calls. |
| Sods with a guest kernel | The same Sods CPU plus physical RAM, translation and device effects | The guest kernel owns tasks, page tables, the filesystem, system calls and terminal drivers. |

In the [Sods Linux batch API](../sods/linux/ARCHITECTURE.md), the guest
kernel owns the system calls and muk's small init runs as PID 1. The
checkpoint and dirty pages belong to that Sods instance.

Ricebox distribution authenticates and supplies inputs. Muk handles
container setup. Neither is a CPU tier. The existing Ricebox launch keeps
its explicit TSLinux selection, inline or with Workers. No failed machine
launch is converted into a kernel-less task.

## Entry and verification

The current [file process](file-process.ts) and [mapped task](mapped-files.ts)
consume the [userspace API](../sods/userspace.d.mts). Sods returns the
task's pending call. TSLinux decides which descriptor or mapping it
denotes, transfers data under the current grant and replies once.
The [machine entry](../sods/src/sdk/index.ts) is independent of this API.

From `ricebox/sods`, check these boundaries with the same Wasm artifact.

```sh
make compiler runtime-test-fixtures
SODS_WASM="$PWD/compiler.wasm" node --test \
  ../tslinux/test/file-process.test.mjs ../tslinux/test/launch-input.test.mjs \
  ../tslinux/test/mapped-task-stop.test.mjs test/runtime/machine.test.ts
```

## Earlier Ricebox translator interface

The examples below describe the wider Ricebox integration. The top-level
`index.ts` and `run.ts` still depend on the former
`sods/runtime/translation/translator.ts`. The older kernel dispatcher
also imports `sods/runtime/translation/x87.ts`. Both files are absent
from this revision. The checks above cover the live userspace interfaces.
The older launcher still needs a migration.

The private Ricebox npm tarball exposes `ricebox/tslinux`. Supply verified
translator bytes and file data; imports do not start a guest.

```ts
import {linux, loadTranslator, Vfs} from 'ricebox/tslinux';

const translate = await loadTranslator(translatorBytes);
const vfs = new Vfs();
vfs.writeFile('/bin/program', programBytes, 0o755);
const kernel = linux({vfs, translate, inline: true, console: hostConsole});
const status = await kernel.spawn('/bin/program', ['/bin/program'], [], '/');
// status is a Linux wait status, not a decoded exit code.
```

Keep the VFS alive until mappings, images, delayed readers, and Workers retire.
`RemoteKernel.close()` requests termination; await `snapshotWorkerStops()`
when observed Worker retirement is required. Guest exit is not a host stop
or sink-completion receipt. Shared Worker execution needs the existing
cross-origin isolation headers.

From the repository root (native fixtures require the Sods/musl toolchain):

```sh
sh ricebox/tslinux/test/programs/run.sh
sh ricebox/tslinux/test/muk/run.sh BUSYBOX
sh ricebox/tslinux/test/prompt/run.sh
node --test --test-concurrency=3 ricebox/tslinux/test/runtime/*.test.ts
SODS_INLINE=1 node ricebox/tslinux/run.ts PROGRAM
```

The Node runner uses the translator under `ricebox/sods/target` by default.
See `run.ts` for its `--root`, `--cwd` and `--tty` options.

## Source-bound prepared executables

`index.ts` additionally exports `captureExecutableSource`,
`preparedLinux` and `PreparedLinuxError`. Existing `linux({translated})` and
byte-bearing file APIs are unchanged. The caller authenticates its release,
source digest, translated artifact and shared-memory preparation mode; origin
and size alone do not prove content identity or translation correctness.

Capture the canonical file before overlays:

```ts
const source = captureExecutableSource(vfs, '/usr/bin/program', {origin, size});
// Ordinary overlays may now replace names without receiving the old image.
const {kernel, attached} = preparedLinux({
  vfs, translate, inline: true, console: hostConsole,
  executables: [{key, source, module: compiledAot, segments, shared: false}],
});
```

A token is opaque and realm-local, not a transferable descriptor or a public
inode. Attachment uses that exact Vfs/inode/revision, never a path relookup.
Changed sources are not attached; ordinary exec remains in the selected
TSLinux mode. Duplicate keys or
inodes, foreign tokens and malformed admission are rejected before kernel
construction. Execution permissions, credentials and mount restrictions are
still checked by Linux when the program runs. Canonical payloads are not read
merely to attach an image.

Dirty mapping settlement invalidates the file revision **before** any canonical
or alias publication. A failed partial publication, abandonment or retry cannot
revive an old AOT/cache/keeper association. Revision is conservative invalidation
evidence, not a receipt for a completed write. Per-run committed-prefix and alias
ordering remain unchanged.

If attachment fails after construction, `PreparedLinuxError` retains the actual
`kernel` and earlier `attached` images for explicit cleanup. It does not promise
rollback or physical Worker stop. Existing constructor-failure ownership limits
are unchanged. The source/tree owner must still outlive all kernels, mappings,
images and delayed readers. Linux authority and regular payloads remain in the
TypeScript runtime.

**muk runs here.** Every call it makes is answered as Linux answers it (read off muk's own sources and this
kernel's tables by `test/runtime/asks.test.ts`: a call muk comes to make that is not answered fails it), and muk's
own corpus passes with muk on this Linux: `sh test/muk/run.sh BUSYBOX` runs `ricebox/muk/test/muk.sh` and
`hostile.sh` whole inside TSLinux, the same C muk translated, each box made by clone into namespaces, open_tree and
move_mount, pivot_root, its mounts, a terminal of its own and the filter, and saying of itself what it says on
Linux.

**prompt runs here.** `sh test/prompt/run.sh` runs prompt's own check of it (`ricebox/distribution/terminal/test/attach.c`, the
same program as on Linux) inside TSLinux: the same Rust prompt, translated, in front of one terminal this kernel makes
and given another, its signals read as a file (signalfd).

**A box in node is made by muk.** What compares the root's programs here and on Linux (`ricebox/distribution/verification/programs.ts`,
`ricebox/distribution/verification/commands.ts`) runs each in one box, `muk run` of one config.json, made by the same muk on both: 554 of the
root's 555 programs and every line of work say the same (the one apart says which processor it runs on).

**On the existing kernel-less execution path, Muk creates the box and Prompt or the page supplies its terminal.** In a page's
Worker (`ricebox/distribution/runtime/worker.ts`) and in node, the root's programs run in a box `muk run` makes on
this Linux, of the bundle ricebox writes for every host (`ricebox/distribution/src/bundle.rs`); on a Linux machine the
same bundle is run by the same muk on its kernel (`ricebox/distribution/src/run.rs`), and at a person's
terminal the box has one of its own, its other end held by `prompt attach`. In a page the terminal is the page
itself: this kernel's console, lent to the box by its name (it is the box's /dev/console). `node
ricebox/sods/runtime/targets.ts --owed` lists every line owed (every row above that is not verified or excluded),
and ends 1 while there is one: a release of ricebox under its own name is held to it (`why/build/release.sh`), and is
not made while anything is owed.

The implementation-ownership summary from `targets.ts --one` is:

No box and no terminal is made by anything but muk and prompt.

This describes container creation and native terminal attachment, not host
coverage. Browser console integration remains the page's responsibility.

**What lies past the machine is asked of whoever was given** (`linux({outside})`: `kernel/sys-net.ts`). This
Linux has its loopback and nothing else of its own. A TCP connect or a UDP datagram of the machine's own network
to an address that is not the machine's is handed over: a stream's far end is the outside's to open, refuse, write
to and read from, with the room a stream has; a datagram is its to answer. Who answers is not known here (cowboy
does, `../cowboy`); a box in a network namespace of its own has none, as with the network off.


### Monotonic timer descriptors

The guest supports `timerfd_create(CLOCK_MONOTONIC)` with `TFD_NONBLOCK` and
`TFD_CLOEXEC`, timerfd set/get, blocking and nonblocking expiration reads, and
read readiness through poll/select/epoll. Relative and absolute monotonic
timers can be one-shot or periodic. `TFD_TIMER_CANCEL_ON_SET` has no effect
on this clock. The open file description owns the timer and its pending count;
closing its last reference cancels its scheduled wake. The guest services
clock and timer queue drive it without a host descriptor.

Other clock IDs and unknown flags are rejected (`EINVAL`). Wall-clock
cancellation, suspend-aware/alarm clocks, checkpoint tick injection and
timer-specific proc fdinfo are not implemented. Vectored reads follow
the timerfd `read_iter` in Linux 6.12. The shared epoll table
still keys subscriptions by numeric fd: reusing a closed descriptor's number
in the same epoll instance is not supported. The static [`timerfd.c`](test/programs/timerfd.c) fixture compares guest and native
behavior without a display.

### Runtime tests

The development runner reads its default artifacts under `CARGO_TARGET_DIR`
(or `ricebox/sods/target/`). `SODS_NATIVE` and `SODS_TRANSLATOR_WASM` can
select artifacts explicitly. `SODS_BLOCKS` and `SODS_RUN` require the native
translator, because their trace and run-cut options are not part of the Wasm
translator's API. The runner caches complete modules by translator digest
under its Cargo target directory. A concurrent run does not delete another
translator's cache.

The runtime tests can run without a guest root. Build the translator and the
native fixtures with `test/programs/run.sh` for the executable integration
cases. To use translators built in another directory, set `SODS_NATIVE`,
`SODS_TRANSLATOR_WASM`, and `SODS_CURRENT_TRANSLATOR_WASM` to the matching files.
The last variable explicitly opts in to assertions about the current source.

BusyBox integration tests need an ELF, its whole-program translation, and
the translator that prepared the release. Run the following from the
repository root with a prepared web root and a new output directory:

```sh
node ricebox/distribution/verification/test/fixtures/stage-sods-userland.ts WEB_ROOT target/sods-release-fixture
SODS_TEST_USERLAND_DIR=target/sods-release-fixture node --test --test-concurrency=3 ricebox/tslinux/test/runtime/*.test.ts
```

An explicitly selected fixture must contain `busybox`, `busybox.wasm`, and
`sods.wasm`. Omit the variable to run without the BusyBox-dependent cases.
Building a web root does not prepare or select a test fixture.

### Arithmetic flags across calls

Calls preserve the callee's actual CF/PF/AF/ZF/SF/OF result, including flags the
callee leaves unchanged. Unknown callees and nonlocal returns retain all six;
a normal continuation's needs alone are not sufficient when a guest changes a
return address. A transitive quiet function that neither reads nor modifies any
of these flags leaves their shared state untouched. Its caller can keep flags in
locals on normal return, publishing them only if it returns somewhere else.
This proof excludes unknown calls, traps, loops, recursion and external jumps.

A nontransparent quiet callee is handed its exact entry's input demand, not the union
loaded for all entries of its function. It still publishes all six flags on return.
A caller takes back only the flags its normal continuation needs, after the nonlocal
return branch has retained the full published state. At ordinary CFG boundaries,
held flags cover the union of local and external successor demand. Instruction-internal
partial updates and quiet-call nonlocal publication retain full holding. A deferred
CMP difference is shared only when several demanded formulas use it; a conditional
save cannot establish that difference on the path that skipped the save.

The optimization avoids unconditional packing at every known quiet call. For the
same 64-call, flags-unused ELF, generated function bodies were 4,650 bytes before
this correction, 11,085 with unconditional preservation, and 4,650 with the quiet
proof. A flags-observing indirect-call fixture still grows from 999 to 1,144 body
bytes. These include helpers/locals and are code-size observations, not a general
runtime speed claim or a lower-bound proof.

AF occupies bit 5 of the packed `G_FLAGS` convention; bits 0–4 and the global
index are unchanged. Main and additional modules and host signal conversion must
use the same convention. Rebuild content-addressed translations after a translator
change: structural Wasm compatibility is not proof of matching flag semantics.
The current-source call regression covers direct/indirect, whole/incremental,
partial updates, AF and a verified depth unwind. This is not a complete proof of
all x86 flag-producing instructions or every syscall-resume path.

`branch-counter-current.test.ts` separately checks JRCXZ/JECXZ counter width,
taken and fallthrough paths, unchanged counter/flags, and CMP/TEST immediately
before these branches without flag-condition fusion. The depth-unwind fixture
continues to use DEC/JZ so its acceptance does not depend on this instruction.
LOOP/LOOPE/LOOPNE lowering remains a separate gate, not covered by these checks.

For the same pinned root 0.6.5 ELF inputs, whole-translation gzip level 9 is now
2,891,098 bytes for bash and 1,714,641 for BusyBox, 99,666 fewer bytes in total than
the published full-preservation correction. Native and Wasm translators produced
byte-identical modules. These are artifact-size measurements, not a passed browser
cold-start budget or a runtime speed claim. Input identities and the broader
ownership/compatibility gates are recorded in [the runtime contract](../../docs/runtime-foundation.md).
