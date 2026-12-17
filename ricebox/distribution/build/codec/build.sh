#!/bin/sh
# Offline after the standard Ricebox source acquisition. No package from the
# user's old runtime, system library or a network fetch is substituted.
set -eu
[ "$#" -eq 2 ] || { echo 'usage: build.sh PINNED-ZSTD-TARBALL OUTPUT-DIR' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd -P)
. "$here/../../pins/sources.env"
archive=$1; out=$2
[ -f "$archive" ] && [ -n "${WASM_CC:-}" ] || { echo 'provide the existing source tarball and pinned WASI SDK WASM_CC' >&2; exit 2; }
printf '%s  %s\n' "$ZSTD_SHA256" "$archive" | sha256sum --check --strict
mkdir -p "$out"; out=$(cd "$out" && pwd -P)
work=$(mktemp -d "$out/.codec.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
tar -xzf "$archive" -C "$work"
src="$work/zstd-$ZSTD_VERSION"
# The upstream decoder entry below is an ORIGINAL member of the pinned
# tarball. Its normal C includes resolve in lib; no amalgamation is generated.
TMPDIR="$work" "$WASM_CC" --target=wasm32-wasip1 -mexec-model=reactor -std=c11 -Os -DNDEBUG -DZSTD_DISABLE_ASM=1 \
  -ffunction-sections -fdata-sections -ffile-prefix-map="$src"=/src/zstd -I"$src/lib" \
  "$src/build/single_file_libs/zstddeclib-in.c" "$here/decode.c" \
  -Xlinker -Map -Xlinker "$work/decoder.map" \
  -Wl,--strip-all,--gc-sections,--export-memory,--export=allocate,--export=release,--export=decode,--max-memory=268435456 \
  -o "$work/pack-zstd.wasm"
node --input-type=module - "$work/pack-zstd.wasm" "$work/decoder.map" <<'JS'
import {readFileSync} from 'node:fs';
const module=new WebAssembly.Module(readFileSync(process.argv[2]));
// Make new linked SDK objects an explicit notice-review decision.
const map=readFileSync(process.argv[3],'utf8'), objects=new Set([...map.matchAll(/([^/():\s]+\.a\([^()\n]*\)|crt[^/ ():\s]*\.o):\(/g)].map(m=>m[1]));
const expected=['crt1-reactor.o','libc.a(abort.c.obj)','libc.a(dlmalloc.c.obj)','libc.a(errno.c.obj)','libc.a(sbrk.c.obj)'];
if([...objects].sort().join()!==expected.sort().join()) throw Error('review SDK notices for link map: '+[...objects].sort());
const imports=WebAssembly.Module.imports(module);
if(imports.length) throw Error('pack decoder must be freestanding: '+imports.map(x=>x.module+'.'+x.name));
const result=new Set(WebAssembly.Module.exports(module).map(x=>x.name));
for(const name of ['memory','_initialize','allocate','decode','release']) if(!result.has(name)) throw Error('missing decoder export: '+name);
JS
# Distribute the upstream BSD license alongside the binary.
printf '%s  %s\n' 7d677e434c9529829d6285cbc3ac0066b0d33adbc2469077e029492f140782c7 "$here/wasi-sdk-34.NOTICES" | sha256sum --check --strict
cp "$here/wasi-sdk-34.NOTICES" "$work/wasi-sdk-34.NOTICES"; mv "$work/wasi-sdk-34.NOTICES" "$out/wasi-sdk-34.NOTICES"
cp "$src/LICENSE" "$work/zstd.LICENSE"; mv "$work/zstd.LICENSE" "$out/zstd.LICENSE"
mv "$work/pack-zstd.wasm" "$out/pack-zstd.wasm"
printf '{"name":"zstd","version":"%s","sourceSha256":"%s","sdk":"wasi-sdk-34"}\n' "$ZSTD_VERSION" "$ZSTD_SHA256" > "$work/source.json"
mv "$work/source.json" "$out/source.json"
sha256sum -- "$out/pack-zstd.wasm"
