# Acquisition and composition

Ricebox composes already-built packages from a supplied cache. The cache can
come from the [source build](../../../.github/actions/root-packages/action.yml),
[Otter](../../otter/) or another trusted provider. Pass `packages` to replace
the [standard selection](../build/default-packages.ts). Acquisition belongs to
the caller and happens before composition.

The standard userland includes BusyBox and Bash, filesystem and text tools,
terminfo, search and archive tools, JSON/YAML and SQLite, Git, editors, TLS
certificates, time zones, and the GCC/Make C toolchain. The browser receives
release data on demand. The list follows the existing Ricebox recipes for
[Issue #80](https://github.com/elysia090/os-length3/issues/80). Additional runtimes,
persistence and service integration are tracked in its successor issues.

## Local artifacts

`ricebox/distribution/RELEASE` supplies `0.0.1` for newly built artifacts. From
the checkout, assemble a native archive using a prepared package selection:

```sh
sh ricebox/distribution/build/assemble.sh SELECTED_PACKAGES NEW_NATIVE_DIR
```

The output contains `ricebox-0.0.1-x86_64-<sha256>.tar.zst`, `SHA256SUMS`,
and `manifest`. The archive contains the selected guest tree and its manifest.
The assembler does not add a launcher or site/demo files from the checkout.
The `length3-root-v3` format and guest inventory
paths are compatibility identifiers, not release names. Why uses its own
composition step to add its overlay; that is not a Ricebox artifact.

For browser use, `prepareDistribution` builds static layers from a supplied
package cache and pinned tools without acquisition. To derive layers from an
existing archive instead, use `build/distribution.sh ARCHIVE NEW_LAYER_DIR`
with the local Rust/C toolchain and dependencies already available. The generated
`webroot.json` records the source archive's version, exact size and SHA-256.
Serve its files at a caller-chosen URL; the archive itself is a separate output.

These are local build instructions, not a download URL for Ricebox 0.0.1.
Verify an externally supplied artifact against a digest and size from a trusted
source. Do not rename or repin old OS Length3 artifacts under the Ricebox name.
Public release remains subject to the target readiness check:
`node ricebox/sods/runtime/targets.ts --owed`.

## Prerequisites

The generated local npm package declares Node `>=22.18`. Use Node 24 to generate
that package from repository sources, as shown in the [setup guide](../README.md#standalone-bundle-and-embedding-sdk).
Composition also requires Linux shell tools, GNU tar and zstd. ricebox does not
install these prerequisites.

Supply either integrity-pinned `tools` for the translator, native sods executable
and muk, or an explicit source `toolchain` for development. Source builds require
the corresponding Rust/C toolchains and Wasm target. Translator and AOT artifacts
provide executable code, not alternate file ownership; regular guest payloads
remain in sods' TypeScript Vfs.

## Acquire, then compose

```ts
import {defaultPackages, prepareDistribution} from 'ricebox/prepare';

// acquirePackages belongs to the caller's selected acquisition provider.
const selected = await acquirePackages({
  catalog: pinnedCatalog,
  packages: [...defaultPackages],
  cache: downloadCache,
});
const distribution = await prepareDistribution({
  ...selected,
  output: newOutputDirectory,
});
```

The selected value supplies `packages`, `packageCache` and, when available,
pinned `tools`. If it supplies no tools, add them or a source `toolchain` explicitly.
`prepareDistribution` rejects a `catalog` field: acquisition must finish before
composition. It does not silently choose another cache or provider.

For Vite, use the same inputs in an async configuration:

```ts
import ricebox from 'ricebox/vite';

// selected is the acquired package/cache/tool selection above.
export default {
  plugins: [ricebox({build: {...selected, output: newOutputDirectory}})],
};
```

Alternatively pass `distribution: existingDistributionDirectory` to stage an
already prepared distribution. Do not pass both `build` and `distribution`.
Serving these assets is distinct from running guest programs and from deploying
a service.

### Standalone Ricebox

Build from a prepared **indexed Ricebox** guest and a pinned Node executable
with its license, all already present locally. This build uses Node 24
and the repository's locked tooling.

```sh
node ricebox/distribution/build/standalone.ts \
  PREPARED GUEST_PINS.json NODE NODE_SHA256 NODE_LICENSE NEW_DIRECTORY
```

Supply the trusted SHA-256 values of `webroot.json` and `muk.json` as
`webrootSha256` and `mukSha256` in `GUEST_PINS.json`. This build rejects
an old product or non-indexed root. Keep the completed directory together.
The host runtime sits outside `payload/`; do not move just the launcher.
The payload manifest records the guest pins and each file digest, including
the exact reusable Worker and CPU files. A consumer can use `payload/guest/`
and its index pin without rebuilding the guest.

On Linux x86-64, run `./ricebox` from the bundle, or invoke its path with a
local workspace directory. It verifies the packaged assets and opens the
installed browser via `xdg-open`. No URL entry, Node/npm setup, server
account, or remote asset lookup is required. A local desktop/browser with
module Workers and Wasm remains required. `./ricebox --version` prints the
bundle version, root digest and execution index digest. Ctrl+C terminates
the local launcher; missing or corrupt assets stop startup before opening
the browser.

By default the guest starts `/bin/sh -i` in an 80×24 terminal. The optional
`ricebox.json` belongs in the selected directory, outside the bundle:

```json
{"terminal":{"argv":["/bin/bash","-i"],"cols":96,"rows":27}}
```

The configuration selects terminal behavior, not a remote or different
guest. If it includes guest pins, they must match the bundle. The selected
directory is a configuration location, not a grant to mount host files.
Writes inside this terminal are session-local; this is not persistent
workspace storage. Use a separate versioned bundle to choose another
pinned guest. As with other local executables, obtain the outer bundle
digest from a trusted publisher; a digest stored alongside files does not
authenticate a wholly replaced bundle.

#### Qualify a bundle offline on Linux

The verification runner needs the repository's Playwright dependency and a
local Chromium. No test driver is included in the end-user bundle. Use an
isolated network namespace; the command changes only the private loopback
interface, not host networking:

```sh
unshare --user --map-current-user --net --keep-caps /bin/sh -c \
  'ip link set lo up && exec node "$@"' sh \
  ricebox/distribution/verification/test/standalone-offline.mjs \
  BUILT_BUNDLE /path/to/chromium
```

It relocates the bundle, withholds Node/npm from the launcher's PATH, captures
the browser-open handoff, and boots a fresh Chromium with its sandbox. It checks
the configured terminal, actual guest command output, local range service,
and refusals for a wrong guest pin and missing or corrupt assets. The system's
default application association is outside this harness.

### Indexed execution for embedders

The standalone terminal still selects the sealed AOT route. An embedder
that chooses inline Sods before launch must pin the bundle's payload
manifest and require `indexed-sods-v1` in `worker.profiles`. Request that
profile in the authenticated activation body using `launchPublished`, with
no startup AOT image. The same verified Worker uses the bundled translator
and its indexed file reader; it does not retry a failed AOT execution or
switch to an archive Worker. The bundled Wasm Muk remains the box maker.
Only unchanged packaged executable inodes can use the indexed translator,
and the initial command must match the executable named in the activation.

To verify this profile with the same loopback-only harness above, substitute
`ricebox/distribution/verification/test/indexed-sods-browser.mjs` for the
script. It boots the packaged Bash, checks input, file output and exit, and
rejects a wrong activation digest, a different startup program and a copy of
a packaged executable outside its owned root identity.

### Static embedding

See the [framework-neutral staging example](#stage-a-static-site-without-the-vite-adapter)
for a site built by an embedding application.

### Embed a staged guest terminal

Link to the staged `index.html` or embed it in ordinary HTML on the same site:

```html
<iframe src="./linux/index.html" title="Ricebox guest terminal" width="640" height="400" loading="lazy"></iframe>
```

The iframe dimensions control the viewport. The guest grid comes from the
declaration. The page keeps focus where the visitor left it. **End guest**
closes admission and **Start a new guest** opens a fresh session on the same
verified root. Guest changes live in temporary storage.

The staged site also includes Everyday. To present frames from a guest surface
owned by the embedding page, import its public browser entry:

```js
import {mountGuestSurface, surfaceFromMirror} from './linux/everyday.js';
```

See the [Everyday surface contract](../../everyday/README.md#embed-one-guest-surface-opt-in)
for the frame source, canvas and input options.

To qualify the starter with a real sandboxed Google Chrome, use an authored
declaration for an interactive Linux shell with `stty` on its path. The test
uses the installed npm package and confirms guest cell dimensions and retained
state across commands inside one nested iframe:

```sh
RICEBOX_STARTER_DECLARATION=/path/to/ricebox.json \
RICEBOX_STARTER_CHROME=/path/to/installed/google-chrome \
  node --test ricebox/distribution/verification/test/starter-browser.integration.ts
```

### Measure the default starter

Run this embedding SDK benchmark from a Linux checkout with Node 24. Supply
a workspace with the bundled SDK fixture installed and no `ricebox.json`.
This measures staging, not the standalone launcher.

```sh
node ricebox/distribution/verification/test/starter-benchmark.ts /path/to/installed/workspace \
  --chrome /path/to/installed/google-chrome --runs 5
```

Each pair uses a fresh browser process with sandboxing enabled. The second
visit retains the first visit's origin cache and starts a fresh guest. The
benchmark verifies a TTY command, searches 32 generated logs with 32,768
lines, archives and compares the restored tree, commits and diffs in a local
Git repository, builds and runs a small C program, and waits for the Workers
to retire. Its JSON records wall time through visible terminal output, the
bytes of completed HTTP response bodies including pack ranges, and the peak
sum of Chrome renderer RSS sampled every 100 ms in each phase. Preview setup
has its own process wall time and RSS. Loopback results measure local
execution and transfer.

### Stage a static site without the Vite adapter

If you already have a prepared distribution, use `ricebox/assets` from Node.
`distributionAssets` verifies the release index and the assets it names, including
Muk. `browserModules` copies the browser JavaScript listed at package build
time, including the module Workers, with their relative paths intact. Neither
acquires packages, builds a distribution, starts guests, or publishes the site.
Save the example as `stage-ricebox.mts` beside your local npm installation.

```ts
import {mkdirSync, writeFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {browserModules, distributionAssets} from 'ricebox/assets';

const [prepared, newSiteDirectory] = process.argv.slice(2);
if (!prepared || !newSiteDirectory) {
  throw new Error('Usage: node stage-ricebox.mts PREPARED_DISTRIBUTION NEW_SITE_DIRECTORY');
}
const assets = [...distributionAssets(prepared), ...browserModules()];
mkdirSync(newSiteDirectory);
for (const [name, bytes] of assets) {
  const file = join(newSiteDirectory, name);
  mkdirSync(dirname(file), {recursive: true});
  writeFileSync(file, bytes, {flag: 'wx'});
}
```

```sh
node stage-ricebox.mts /path/to/prepared-distribution ./new-site
```

Put your HTML beside `new-site/ricebox/` and `new-site/ricebox-js/`. Load your
app with `<script type="module" src="./app.js"></script>`. At the top of `app.js`,
import `createRoot` from `./ricebox-js/distribution/runtime/root.js`, not the
Node-only `ricebox/assets` module. Use HTTPS (loopback HTTP for local previews),
serve `.js` files as JavaScript and `.json` files as JSON, and keep the directory
layout. Stage the full JavaScript tree from one package build; these paths are
not content-addressed, so revalidate them or use a new site prefix per build.
Set `createRoot`'s `base` to the URL of the `ricebox/` layers, including the
final slash (for example, `/ricebox/` at your domain root). The root loader
fetches and checks the guest assets when the app requests a load; no separate
browser preflight is needed.

The app still owns the shell UI and Worker admission; importing the entry
does not start a guest or show a prompt. If the app needs guest frames, stage
with `browserModules({display: true})` and import the separate presenter from
`./ricebox-js/everyday/src/surface.js` only when wanted. The default staged
modules do not include it. Serving the layers on your domain is not a guest
execution relay.

### Verify the static host's pack transport

Local staging verifies bytes, not the serving host's HTTP behavior. To check
range efficiency on a preview or an authorized deployment, send a `GET` with
`Accept-Encoding: identity` and `Range: bytes=START-END` to one actual staged
`ricebox/packs/<digest>.pack` URL, under the same site prefix as the app. Choose
a nonempty proper subrange from the verified local pack. A passing response
is `206` with `Content-Range: bytes START-END/TOTAL`, where `TOTAL` is the
indexed pack size, no content transformation, and bytes that match the same
staged slice. `HEAD` and `Accept-Ranges` alone do not establish this.

A `200` means this request was not served as a range. The runtime supports a
valid whole pack in that case, but may have to transfer and buffer the whole
pack for a small read. Close the probe response without reading the rest; it
does not verify full-body fallback integrity or measure browser cache reuse.
Run this check outside the app. No visitor-side preflight is needed.

## Ownership and failure

The caller owns the downloaded cache and tool inputs and must keep them stable
while preparation reads them. Composition checks integrity again because prior
acquisition does not make host files immutable. It does not provide a transactional
snapshot against concurrent mutation.

Use a new output directory. A complete output is renamed into place only after
composition succeeds. On failure, ricebox removes its temporary build directory,
not the provider's cache or earlier acquisition results.

Asset collection retains the selected stored bytes and enforces a per-asset limit,
not a total memory budget. Translation, archive construction and compression have
separate work and retention costs; the composition interface makes no speedup or
fixed syscall-count promise.
