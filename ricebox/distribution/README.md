# ricebox distribution

Ricebox builds a product-independent Linux root from pinned package sources and
produces integrity-checked layers for deployment. `RELEASE` sets the default
version for new Ricebox artifacts, currently `0.0.1`. The legacy OS Length3
release remains `0.6.5`; Why sources that version from `why/LEGACY_RELEASE` and
consumes existing artifacts only through its unchanged pins.

Native execution uses [muk](../muk/) to create a Linux container and the
[terminal helper](terminal/) to attach its terminal. A browser page and Node run the same root in a
[Sods](../sods/) machine with an unmodified Linux kernel, where the same muk makes the container.
The embedding application supplies input, output, persistent storage and service authorization. Static hosting, including
Cloudflare hosting, does not imply execution inside that host's isolates.

## Setup

Run the following commands from the repository root with Node 24 and a built
package cache in `target/root-packages`.

```sh
node ricebox/distribution/build/npm.ts NEW_DIRECTORY
cd NEW_DIRECTORY
npm pack --ignore-scripts
```

The output directory must not exist. The build composes the standard guest and
includes its prepared layers, the launcher, and the Everyday presenter. Use
`--package-cache CACHE` to select another built cache or `--runtime-only` for a
library tarball whose consumer supplies a guest. See [Acquisition and composition](docs/installation.md)
for prerequisites and [the package build used in CI](../../.github/actions/root-packages/action.yml)
for the source cache. The generated tarball is private and requires Node 22.18
or newer at installation.

For offline installation and a first browser session, see [Run the Ricebox starter](docs/installation.md#run-the-ricebox-starter).
An optional local declaration can change the terminal or pin a different prepared guest.

The package exports `ricebox` (`createRoot` and its types), `ricebox/everyday`
(the optional presenter), `ricebox/prepare` (composition), `ricebox/assets`
([framework-neutral static staging](docs/installation.md#stage-a-static-site-without-the-vite-adapter)), and
`ricebox/vite` (the Vite adapter, with the existing `distributionAssets` alias).
Repository paths are not additional package exports. Native build prerequisites
are not installed by this package.

## Source map

| Path | Responsibility |
| --- | --- |
| `src/unpack.rs`, `src/held.rs` | Archive extraction, integrity and installed-root ownership |
| `src/bundle.rs`, `src/run.rs` | Container configuration and native launch |
| `terminal/` | Native terminal attachment helper |
| `format/manifest.ts`, `format/pack.ts` | Stored descriptors, pack format and integrity checks |
| `format/machine.ts` | The parts of the machine a root runs in |
| `format/mount.ts` | Lazy mounting through a caller-supplied port |
| `format/inventory.ts` | Pure inventory comparison |
| `runtime/root.ts` | Release loading, the Workers that run it, and cache policy |
| `runtime/guest/guest.worker.ts`, `runtime/guest/machine.ts` | One machine in its Worker: boot, a box at a time, terminal and control line |
| `runtime/guest/tree.ts`, `runtime/guest/box.ts` | The root and what a session keeps, as the machine mounts them; the box's configuration |
| `runtime/console/` | The system console: a machine without a root, its page's end and its Worker |
| `runtime/program/` | One static program without a machine, on files its caller lends |
| `runtime/release/pack-reader.ts`, `runtime/release/download.ts` | Range reads, downloads and integrity |
| `runtime/release/cache.ts`, `runtime/release/check.worker.ts` | Browser cache storage and off-thread integrity checks |
| `runtime/release/directory-tree.ts` | Directory listing projection |
| `decoder/` | The pack decoder, as WebAssembly |
| `build/` | Package assembly, source builds, the machine and artifact production |
| `deployment/` | Local readers, asset collection and running a program in Node |
| `integrations/vite.ts` | Composition and asset emission through Vite hooks |
| `starter/` | The first page of an installed package: one terminal on the machine |
| `packages/`, `pins/` | The recipe of each package, and the sources and advisories they are pinned to |
| `etc/`, `usr/` | Files of the root that are ours |
| `maintenance/` | Looking for updates and advisories, by hand |
| `verification/` | Release parity, and the same programs here and in the machine |

`format/` has no execution, sods, host-API or product dependency. Producers,
readers and runtime use this shared stored-format contract.
The browser, local reader and deployment adapter bind the authenticated index
to the release’s root digest and version before using it.

## The machine

A release's index names five parts beside its packs: the compiler, the pack
decoder, the kernel, the first program and muk. `build/machine.ts` makes them
from this tree. A root released without a machine is served with one in
`machine.json`. See [execution and file ownership](../../docs/runtime-foundation.md)
for what each part does.

`deployment/warm.ts` starts that machine, runs a shell in it three times and
saves it beside the root in `warm.json`. A page that has the saved machine
goes on from there: it starts no kernel, and has what starting a shell runs
translated already. The saved machine is larger than what starts one, so a
first visit starts its own, and fetches the saved one for the next visit once
the shell waits for input. The saved machine belongs to one compiler, kernel
and first program, and knows nothing of the root's files.

```sh
node ricebox/distribution/deployment/warm.ts WEB_ROOT --shell /bin/bash -i
```

The kernel is Linux built from its pinned source by
[`build-session.sh`](../sods/linux/build-session.sh), which needs a C compiler,
make, flex, bison, bc, xz and libelf's headers. The compiler needs Rust with the Wasm target, and the
two guest programs need a C compiler for x86-64 Linux.

Run a program of this computer, or of an unpacked root, in the machine:

```sh
node ricebox/distribution/deployment/run.ts /path/to/static-program ARGUMENT
node ricebox/distribution/deployment/run.ts --root ROOT_DIR /usr/bin/git --version
```

A program built or copied inside a running guest runs there as it would on
Linux. No translation of it is published or stored with the root.

## Build, deploy and verify

- `build/packages.sh` builds a pinned source-package cache. `fetch-sources.sh`
  verifies downloads, and `lift-dependencies.sh` applies recipe-selected updates.
- `build/assemble.sh` assembles selected packages. `package-database.ts` writes
  their inventory; `script-interpreters.ts` checks interpreters in the guest root.
- `build/default-packages.ts` names the standard userland. `build/prepare.ts`
  composes it or an explicit selection using pinned tools or a source toolchain.
- `build/distribution.ts` produces the packs, the index and the machine.
  `build/distribution.sh` stages them and only then replaces the output.
  Replacing an existing directory is not an
  atomic exchange: pause readers during replacement. On a failed restore the
  previous tree remains in the reported recovery directory.
- `deployment/assets.ts` validates and collects assets without building or
  executing them. It retains selected stored bytes in a Map; its size limit is
  per asset, not an aggregate memory bound.
- `deployment/local.ts` reads packs lazily. Call `close()` on success or failure
  to release open descriptors. Later reads can reopen them.
- `verification/inventory.ts` compares installed directories or native archives
  with complete decoded distributions. Verification checks whole packs and
  individual files, including their hashes.
- `verification/programs.ts`, `verification/commands.ts` and `workloads/` compare
  each program here and in the machine. These tools are not production package exports.

The web layer builder admits at most three compressions and 224 MiB of input
bodies at once. A larger member runs alone. The archive can hold one more
member while waiting, not a queue of bodies. Workers take ownership of complete
disposable buffers and return them when compression saves no bytes; inputs shared
with the allocator are not moved. Archive reads, compression
scratch and the selected stored bytes for pack assembly still have separate
costs. This is not a process-memory limit. The pool stops admission on failure
and awaits all build Worker terminations; failed termination remains unconfirmed.

## Tests

`npm test` runs the distribution’s fixture-only tests, including package
assembly, packaging, deployment and the Vite integration. They do not need a
downloaded root or a built machine.

The execution tests build the machine, or take the parts of it that
are already in the directory `RICEBOX_MACHINE` names:

```sh
node ricebox/distribution/verification/guest/programs.ts
sh ricebox/distribution/verification/guest/muk.sh "$(command -v busybox)"
sh ricebox/distribution/verification/guest/terminal.sh

RICEBOX_RELEASE_DIR=/path/to/webroot \
  node --test ricebox/distribution/verification/test/release-shell.integration.ts
```

The first runs each program and shell line on this Linux and in the machine
and compares output and exit status. It also interrupts a flood at a terminal
again and again: nothing of the flood may come after the signal. The second
runs muk's own corpus there and needs a static BusyBox. The last checks every
asset of a prepared web root and runs its shell.

### Native installed-root socket check

The Linux x86-64 `Commands` CI job runs the proof as an unprivileged user with
the static BusyBox of the pinned root. On an already compatible runner, from
the repository root:

```sh
cargo run --locked -p ricebox --example native-socket-proof -- ROOT_DIR/usr/bin/busybox
```

The test needs Rust, Node, a C compiler
with static libc, GNU tar, zstd and a runner that allows Muk's normal native
namespaces/mounts and pathname AF_UNIX sockets. A missing prerequisite fails the
test. Do not change host security settings to make it pass.

The proof assembles a synthetic native archive, rejects a wrong digest, installs
and selects the matching archive in temporary state, and runs its BusyBox shell
with Muk built explicitly from this checkout. A baseline checks for a missing
guest path. After the synthetic host peer starts listening, the guest with no
lend must get `ENOENT` on connect. A second launch grants one read-only socket
path, verifies that the neighboring canary is absent and the `/run` mount is
not marked read-only, and connects to the peer. Both endpoints pass size-sealed memfds and verify shared
writes after their creator closes the FD.

The test requests a separate network namespace rather than sharing the host's
network. It does not audit network or filesystem isolation. There is no
persistent installation, real display or real host service access, and no claim
about a released installer, Wayland, Everyday UI, or Sods-to-host transport.

## Dependency maintenance

`maintenance/updates.py` checks upstream releases and writes verified candidate
`NAME.next` files in the current directory; it does not replace pins or build a
release. `maintenance/advisories.sh` extracts sources into temporary storage,
applies the builder's dependency adjustments and queries vulnerability data.
Both may access the network and remain separate from runtime and composition.

### One program without a kernel

`runtime/program/packed-file.ts` runs one static program of a release by
itself, on the descriptors its caller lends. It uses the release's compiler
and decoder, checks every byte it reads against the index, and refuses a
program whose permissions do not allow it. The program can read, write,
position, duplicate and close those descriptors and end. There is no terminal,
process or kernel, so any other system call ends the run with an error that
names it. This check builds a small release and runs its
program natively, in Node and in a Chromium Worker:

```sh
CHROMIUM_PATH=/path/to/chromium \
  node --test ricebox/distribution/verification/test/packed-file.integration.ts
```
