# Repository structure

[Why](../why/) is a product. [Ricebox](../ricebox/) is the reusable Linux
foundation it uses. A consumer can assemble a Ricebox root, build Muk, or
translate a program with Sods independently of Why.

## Ownership

| Path | Owner and entry point |
| --- | --- |
| `why/` | The Why Rust core, web and desktop applications, CLI, and hosted Remote. Product decisions include which releases are trusted, what storage and input/output to lend a guest, and how to authorize its operations. |
| `why/ssh/` | Why’s local SSH policy and host adapter. Guest networking is a separate component in `ricebox/cowboy/`. |
| `why/shipto/` | Why's Remote clients and synchronization adapters. The hosted service in `why/shipto/remote/` shares SSH scope values and release pins with the product. The clients and service do not import each other’s implementations. |
| `ricebox/distribution/` | The neutral distribution: package recipes, native archive, web layers, and their execution and delivery adapters. See the [distribution guide](../ricebox/distribution/README.md). |
| `ricebox/sods/` | The translator and its ABI, the machine's devices, and the build of the Linux it boots. See the [public entry points and target table](../ricebox/sods/README.md). |
| `ricebox/cozaic/` | A limited-C compiler boundary, targeting Linux x86-64 ELF from a native or browser host; it does not execute the artifact. |
| `ricebox/muk/` | The native Linux OCI runner. Its external interface is an OCI bundle and a process, not a library or a root distribution. |
| `ricebox/you/` | Directory history and tree search commands. |
| `ricebox/otter/` | Guest command help, pinned package acquisition and independent host workload measurement. Catalogs and profiling do not own distribution assembly or execution. |
| `ricebox/cowboy/` | Guest networking and the relay protocol. Who may use a relay is the product's decision. |
| `ricebox/everyday/` | What a person sees: stylesheet values, one guest window, and the terminal. Why's device and service adapters stay in Why. |
| `ricebox/prompt/` | Which shell to start when no command was asked for, and the first program of the system console. |
| `ricebox/host/` | What a page and Node offer under different names, for the parts that run in both. |
| `ricebox/baremetal/`, `ricebox/wasmcpu/` | Experiments: Ricebox programs without a kernel under them, and a circuit that executes WebAssembly. No release contains them. |
| `ricebox/toolchain/` | Shared build support for the freestanding C components. It is not a runtime package. |
| `docs/` | Shared contracts and the reasoning behind them. Put component setup and API details beside their implementation. |

The Cargo and npm locks, TypeScript settings, CI and cross-repository checks
live at the root. A shared build workspace is not a runtime dependency. Build
outputs do not belong in the source tree or in a runtime dependency graph.
[Why's build tools](../why/build/) compose the product's guest root, prepare
or fetch its web assets, and build the browser's Rust core. They consume
Ricebox's build tools and formats; Why's runtime does not import them.

## Dependency direction

```text
Why ──► distribution, cowboy, everyday, prompt
        distribution ──► sods, muk, everyday (its starter page), the commands
        cowboy ──► sods, its host-facing types
        muk, you, otter ──► toolchain
```

- Muk and Sods share a Linux ABI contract; neither imports the other's
  implementation. A host runs Muk on its own Linux, or on the one that a
  Sods machine boots.
- The distribution's [terminal helper](../ricebox/distribution/terminal/)
  receives a terminal descriptor and attaches to it. Muk creates the terminal
  and gives the other end to its caller. The helper starts no process.
- The Why browser worker owns local IndexedDB persistence. Its transaction
  adapter takes an already opened database. It does not choose a volume or
  authorize a guest, and it is not a general Ricebox persistence feature.
- Why can add its CLI and defaults to an archive it creates without
  introducing a dependency on product code in Ricebox. The native runner and
  the web loader are different host adapters for the same guest content.

## Distribution boundaries

- [`format/`](../ricebox/distribution/format/) describes packs, manifest
  identities, inventory and the mounting contract. It contains no host I/O.
- [`build/`](../ricebox/distribution/build/) turns selected, already built or
  pinned packages into the root and layers. It is not a dependency of the
  execution runtime.
- [`runtime/`](../ricebox/distribution/runtime/) handles loading, caching,
  startup, and the Worker on the web execution path.
- [`src/`](../ricebox/distribution/src/) holds the native Rust archive and
  container integration.
- [`deployment/`](../ricebox/distribution/deployment/) reads and serves
  prepared artifacts; [`integrations/`](../ricebox/distribution/integrations/)
  connects the build or a prepared distribution to Vite.
- [`verification/`](../ricebox/distribution/verification/) tests the finished
  native and web forms against each other. Build and runtime code do not
  import verification.

The source paths are not npm entry names. Inspect the generated package
manifests for `ricebox`, `ricebox/prepare`, `ricebox/vite` and the four
`sods/*` entries. They are private, installable build outputs, not claims of
registry publication or support for every JavaScript host.

## What is shipped

Each distributable has one producer and one workflow that checks it. "Released"
means a file of a GitHub release (`why/build/release.sh`, `release.yml`).

| Distributable | What it is | Made by | Checked by | Released |
| --- | --- | --- | --- | --- |
| Sods package, `sods-*.tgz` | The compiler and its SDK, for a project that runs x86-64 programs itself. No kernel and no root. | `make -C ricebox/sods package` | `sods.yml` | No |
| Ricebox package, `ricebox-*.tgz` | The page's half of a machine, the build tools and the Everyday presenter, with or without a guest. | `ricebox/distribution/build/npm.ts` | `ci.yml`: Unit, Machine | No |
| Root, `os-length3-linux-*-x86_64-*.tar.zst` | The Linux tree a native Prompt runs, with the why command in it. | `why/build/guest-root.sh` | `root.yml` | Yes |
| Web root, `*-webroot.tar` | The same root as packs a browser reads, with the machine that runs it. | `why/build/webroot.sh` | `ci.yml`: Web root, Commands, cowboy | Yes |
| Web app, `*-web.zip` | Why's page with a web root inside. Its hosted form is the same build. | `why/build/web-release.sh`, `npm run build:cloudflare` | `ci.yml`: Selftest | Yes |
| Desktop app, `.deb` and `.AppImage` | Why's window with the why command, muk and the terminal helper beside it. It installs the root and carries no web root. | `why/build/desktop.sh` | `desktop.yml`, `release.yml` | Linux x86-64 only |

Two parts are inside several of these and are not shipped alone:

- **The machine** is five files: compiler, decoder, kernel, first program and
  muk. `ricebox/distribution/build/machine.ts` makes them; `--parts` writes
  them to a directory, and `RICEBOX_MACHINE` names one to use instead.
- **Muk** is one C program. The root, the machine and the desktop app each
  carry a build of the same source.

The macOS, Windows and Linux on Arm bundles are built to check that they build.
No release contains them.

## Checks

[`scripts/units.ts`](../scripts/units.ts) checks TypeScript ownership, Worker module URLs and
public entry points without inferring them from folder names.
[`scripts/runtime-boundaries.ts`](../scripts/runtime-boundaries.ts) also
checks host facilities and dependencies encoded as Worker URLs. Cargo and
the C build suites verify their own dependencies. The package suites load
the generated JavaScript from a different working directory; release
verification checks the names, modes, links and content of both root forms.
`npm test` runs workspace and Ricebox checks in independent processes. Why
suites use the [product unit harness](../why/test/unit/) for application
modules and hosted-service database fixtures.
