#!/bin/sh
# Build the local x86-64 Linux product from two already produced artifacts.
# The native CLI reads the existing Web packs, not a second guest archive.
set -eu
[ "$#" -eq 5 ] || {
    echo "usage: sh why/build/local-package.sh RICEBOX_DIR MANIFEST_SHA256 WEB_ZIP WEB_ZIP_SHA256 NEW_OUTPUT_DIR" >&2; exit 2;
}
here=$(cd "$(dirname "$0")/../.." && pwd -P)
rice=$(cd -- "$1" && pwd -P)
web=$(realpath -- "$3")
parent=$(cd -- "$(dirname -- "$5")" && pwd -P)
result=$parent/$(basename -- "$5")
[ ! -e "$result" ] && [ ! -L "$result" ] || { echo "Output already exists: $result" >&2; exit 2; }
case "$parent/" in "$rice/"*) echo "Output must be separate from Ricebox" >&2; exit 2;; esac
stage=$(mktemp -d "$parent/.why-native.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
cd -- "$here"
version=$(cat why/VERSION)
python3 - "$web" "$4" "$stage" <<'PY'
import hashlib, os, pathlib, re, shutil, stat, sys, zipfile
src, want, stage = sys.argv[1:]; dest = pathlib.Path(stage)
if re.fullmatch('[0-9a-f]{64}', want) is None: raise SystemExit('Invalid trusted Web ZIP SHA-256')
# A private snapshot is both hashed and unpacked. The caller's archive stays
# read-only and cannot change which bytes we unpack after the hash check.
snap = dest / '.web.zip'
with open(src,'rb') as f, snap.open('xb') as o: shutil.copyfileobj(f,o)
with snap.open('rb') as f:
    if hashlib.file_digest(f,'sha256').hexdigest() != want: raise SystemExit('Web ZIP SHA-256 mismatch')
    f.seek(0)
    with zipfile.ZipFile(f) as z:
        seen=set()
        for entry in z.infolist():
            n=entry.filename.rstrip('/')
            parts=n.split('/')
            kind=stat.S_IFMT(entry.external_attr>>16)
            if (n in seen or any(p in ('','.','..') for p in parts) or '\\' in n or
                not (n=='why-local' or parts[0]=='site') or kind not in (0,stat.S_IFDIR,stat.S_IFREG)):
                raise SystemExit('Unexpected Web ZIP member: '+n)
            seen.add(n)
            if entry.is_dir() != (kind==stat.S_IFDIR) and kind:
                raise SystemExit('Unexpected Web ZIP entry type: '+n)
        if not {'why-local','site/index.html','site/ricebox-dependency.json'} <= seen:
            raise SystemExit('Incomplete Web package')
        z.extractall(dest)
snap.unlink()
os.chmod(dest/'why-local',0o755)
PY
# The Web receipt must be byte-identical to the receipt from the same pinned
# independent Ricebox release. Include only the original index outside site.
pin=$(node --input-type=module - "$rice" "$2" "$stage" <<'JS'
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {pinnedRiceboxArtifact} from './why/build/ricebox-artifact.ts';
import {stageNativeCodec} from './why/build/native-codec.ts';
const [rice, wanted, stage] = process.argv.slice(2);
const artifact = pinnedRiceboxArtifact(rice, wanted);
if (!readFileSync(join(stage, 'site/ricebox-dependency.json')).equals(Buffer.from(artifact.receipt))) {
  throw Error('Web ZIP was not assembled from this pinned Ricebox artifact');
}
const name = `index-${artifact.indexSha256}.json`;
const index = readFileSync(join(artifact.guest, name));
artifact.verifyGuestAsset(name, index);
writeFileSync(join(stage, 'ricebox-index.json'), index, {flag:'wx'});
stageNativeCodec(index, join(stage, 'site/webroot/packs'), join(stage, '.native-codec'));
console.log(artifact.indexSha256);
JS
)
export CARGO_NET_OFFLINE=true
build=$(realpath -m -- "${CARGO_TARGET_DIR:-$here/target}")
export CARGO_TARGET_DIR="$build"
target=x86_64-unknown-linux-musl
# These are host binaries, never the guest CLI translated by Sods. Do not
# inherit the workspace's guest-only --emit-relocs link flag.
unset CARGO_ENCODED_RUSTFLAGS
RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static -C link-arg=-no-pie"
export RUSTFLAGS
WHY_PACKAGED_RICEBOX_INDEX="$pin" RICEBOX_INDEXED_ZSTD="$stage/.native-codec" cargo build --locked --offline -q --release -p why --features ricebox/native-indexed-sha --target "$target"
install -m 0755 "$build/$target/release/why" "$stage/why"
rm -r -- "$stage/.native-codec"
install -D -m 0644 why/licenses/zstd-BSD.txt "$stage/licenses/zstd-BSD.txt"
sh ricebox/toolchain/build.sh ricebox/muk/src/muk.c "$stage/muk"
cargo build --locked --offline -q --release --manifest-path ricebox/distribution/terminal/Cargo.toml --target "$target" --target-dir "$build/terminal"
install -m 0755 "$build/terminal/$target/release/prompt" "$stage/prompt"
name=why-"$version"-linux-x86_64.zip
(cd "$stage" && zip -qr "$name" why-local why muk prompt ricebox-index.json site licenses && sha256sum "$name" > SHA256SUMS)
mv -Tn -- "$stage" "$result"
[ ! -e "$stage" ] || { echo "Output already exists: $result" >&2; exit 2; }
printf '%s\n' "$result"
