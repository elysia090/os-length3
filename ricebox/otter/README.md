# Otter

Otter has three independent interfaces. The freestanding guest command
looks up commands and help. The Node catalog tools verify and materialize
selected packages. The host profiler reports evidence about a workload
without requiring the guest, the catalog or Why.

## Command help

`src/otter.c` is a freestanding x86-64 Linux command. In a Ricebox root, run
`otter` for the command table, `otter NAME` for a command, and `otter -k WORD`
to search help. The table and pages come from the root; Otter does not install
packages or launch a guest.

To test the standalone command from a Linux checkout:

```sh
mkdir -p target
sh ricebox/toolchain/build.sh ricebox/otter/src/otter.c target/otter
sh ricebox/otter/test/otter.sh target/otter
```

## Package catalogs

[`catalog/artifacts.ts`](catalog/artifacts.ts) is a Node source entry, not a
Ricebox npm export. Its operations are separate:

- `publishCatalog` writes a local catalog and content-addressed blobs from an
  existing cache. It does not upload or publish to a server. The caller
  supplies runtime dependencies explicitly, independently of build dependencies.
- `resolvePackages` validates the selected dependency closure and returns it
  in dependency order. Unknown packages, cycles and unsafe file layouts fail.
- `acquirePackages` checks an HTTPS catalog against its pinned digest and size,
  fetches or rechecks the selected artifacts, and returns the package cache
  and any pinned tools for the current platform.

[Distribution composition](../distribution/docs/installation.md) is a
separate operation and can use an Otter cache or another trusted provider.

## Host measurement

Install the native CLI, then run the command as usual after `--`:

```sh
cargo install --locked --path ricebox/otter/perf
otter-perf run -- make -j4
otter-perf trace --json chrome-trace.json
```

[Measurement and trace contract](perf/README.md): how CPU, elapsed time,
dependency evidence and observer cost are kept separate. This is a host
binary; it does not add runtimes or profiling permissions to a Ricebox guest.
