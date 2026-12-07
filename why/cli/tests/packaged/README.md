# Native WHY from the same local Ricebox distribution

A Linux x86-64 local WHY package is assembled by `why/build/local-package.sh`
from a pinned standalone Ricebox release and the WHY Web ZIP made from that
release with `why/build/local-web.sh`. The Web site and its authenticated
launch are unchanged. `why-local` opens the Web app; `why` is the independent
native management CLI. The latter does not own or share the Web app's
origin-local IndexedDB data.

The CLI binary contains the original Ricebox index's SHA-256 from the build.
It uses the exact original index (beside the binary, not served by the Web
launcher) and the packs **already in** `site/webroot/packs/`. The normal
local CLI does not use `WHY_HOME/system/current`, an external archive or any
old publisher, even after an error. `why root fetch`, `why root install` and
switching to a different operating-system root are therefore unavailable
in this build. Replace the pinned package to change its base.

Before the native box starts, the index, each pack's table, and each stored
file range are authenticated against the pin, and the files are decoded into
a private execution view. The existing Prompt registration receives its
completed-root receipt only after that projection is whole. Regular bytes, paths, modes and symbolic links
follow the index. Tar serialization, hardlink/inode identity, owners and
timestamps are not reproduced. Muk and the terminal helper are host tools,
not guest assets. Native execution requires Linux x86-64, `openat2` and the
user/mount namespace support Muk uses. Each launch rebuilds its own view
from all authenticated packs, with up to four workers. Large aliases of an
identical authenticated range can be reflinked from the first file just
written in that same view: separate inodes and copy-on-write, never hard links.
When cloning is unavailable, the bytes are written normally. The package
never trusts a cached view from an earlier launch. These native preparation
costs are not part of browser timings. Normal retirement
disposes it; a hard-killed host process can leave its private staging files.

The offline smoke test takes the newly built ZIP and the independently issued
Ricebox package; it compares the raw index, the physical packages, and hashes
of actual files read **in** a native shell against independently decoded
bytes. It also checks the exit code, persisted command output, package damage
and fail-closed behavior despite an existing alternate root.

```sh
unshare --user --map-current-user --net --keep-caps sh -c 'ip link set lo up && exec "$@"' sh \
  python3 why/cli/tests/packaged/offline-root.py \
  WHY_RELEASE/why-0.0.1-linux-x86_64.zip RICEBOX_RELEASE NEW_TEST_DIR
```

The full Web workbench regression is independent of this native test. The
browser site, raw index and all 45 physical packs are unchanged by the native
projection strategy.

### Packaged native decoder

The Linux x86-64 musl local package statically links Zstandard **1.5.7**,
from the same Ricebox index and packs already consumed by its Web build.
There is no extra guest archive and no host libzstd runtime requirement.
At build time, Node's decoder reads only the existing checked range for
`/usr/lib/libzstd.a`. The builder also pins the resulting archive's SHA-256
before passing it to Cargo. The library was made by the existing
`ricebox/distribution/packages/zstd/recipe.sh` from the version and source
SHA-256 in `ricebox/distribution/pins/sources.env`. The ZIP includes
`licenses/zstd-BSD.txt`. Reviewing a new library version requires advancing
the recipe pin, selected static archive pin, decoded ABI version and notice
together, not silently selecting a host library.

At runtime each pack worker owns one decoder and bounded output buffer.
The existing SHA-256 checks precede decoding, whose input must be complete
Zstandard frames whose combined decoded size is exactly the indexed size.
Nothing starts before all workers and the full projection succeed. Neither
legacy root installation nor the Web route changes; their codecs are not
selected on a packaged native failure.

The packaged Linux build uses the existing pinned ring SHA-256 backend
for the entire index, pack table and stored range checks. It computes
exactly the same 32 digest bytes as the portable build. Small packs are
started before bulk writes, with the same worker bound and independent
ownership of each complete pack. These are scheduling and implementation
choices only; they neither admit a partially projected root nor reuse a
previous session's files.
