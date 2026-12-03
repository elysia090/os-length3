# Cozaic

Cozaic targets limited C to Linux x86-64 ELF from a compiler that can run
directly in a browser Worker. A compiler build may itself be WebAssembly;
that is not the format of its output. The compiler does not load or run
ELF and does not require Sods. A separate consumer can link the objects
and run the resulting ELF natively or through Ricebox's Linux runtime.
Cozaic is not used by the product yet.

## Work order

1. Pin the observed GCC/Make contract from the existing Ricebox release.
   `sh ricebox/cozaic/test/gcc-make-contract.sh` runs the reference
   fixture. The fixture specifies behavior, not GCC's private layout or
   byte-for-byte code generation. It is not a claim of full C or C++ support.
2. Produce conforming relocatable objects first. The acceptance suite
   must link Cozaic objects with independent GCC objects in both directions
   and exercise the resulting Linux ABI. Unsupported inputs must fail
   explicitly. A reference compiler, the assembler and linker are test
   tools, not fallback execution paths in the compiler.
3. Prove the direct production path at instruction level before optimizing.
   Keep input observation, semantic work, owned output stores, host boundaries
   and measurement overhead separate. Compare native machine instructions,
   emitted WebAssembly and the browser engine's generated machine instructions
   under the same contract. A local lower bound does not prove wall time.
4. Apply equivalent algebraic transformations and sequential substitutions
   only with semantic tests and a matched wall-time comparison.

See [the instruction-proof contract](LOWER-BOUND.md) for the mapping from
old stages to requirements, proof obligations, and candidate substitutions.

No c2wasm code, generated code, binary, or asset belongs in this component.
The earlier Wasm-target experiments are comparison evidence, not the
ELF implementation.

## First compatibility boundary

The first output is a relocatable ELF64 little-endian x86-64 object.
The fixture exercises symbols and relocation, cross-translation-unit calls,
observable short-circuiting, unsigned arithmetic and single evaluation of a
compound-assignment target. It also records ordinary GCC CLI behaviors:
`-c`/`-o`, preprocessing and assembly modes, diagnostics, and Make dependency
files and rebuild decisions. A first object compiler need not implement
every recorded mode on day one; claim support per passing mode.

Compile and link are separate. Mixed-object link tests use a reference
driver/linker and do not yet require Cozaic to own libc, produce startup
objects, or implement a linker. GCC-compatible driver behavior is a
later independent acceptance surface; same exit status/stdout alone is
insufficient to establish it.


## Local first slice

On x86-64 Linux with a C11 compiler and GNU Make/binutils, build to a
separate output directory. Clang with the wasm32 target and wasm-ld also
build the import-free browser compiler. These are build and reference
test tools; neither compiler artifact invokes a system compiler.

```sh
out="$(mktemp -d)"
WASI_SDK=/path/to/wasi-sdk sh ricebox/cozaic/build.sh "$out/bin"
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/run.py \
  --cozaic "$out/bin/cozaic" --header --report "$out/abi"
python3 ricebox/cozaic/test/cli/test_cli.py --core ricebox/cozaic/src/compiler.c
sh ricebox/cozaic/test/abi/stack/run.sh "$out/bin/cozaic"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/bin/cozaic"
python3 ricebox/cozaic/test/abi/data/run.py --compiler "$out/bin/cozaic"
COZAIC_WASM="$out/bin/cozaic.wasm" COZAIC_CLI="$out/bin/cozaic" OUT_DIR="$out/chrome" \
  node ricebox/cozaic/test/browser/prove.cjs ricebox/cozaic/test/abi/fixture/core.c \
  ricebox/cozaic/test/abi/fixture/peer.c ricebox/cozaic/test/abi/stack/stack.c \
  ricebox/cozaic/test/abi/data/consume.c ricebox/cozaic/test/abi/data/define.c \
  ricebox/cozaic/test/abi/pair/aggregate.c
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/link_objects.py \
  --objects "$out/chrome" --report "$out/browser-abi"
sh ricebox/cozaic/test/abi/stack/run.sh "$out/chrome/stack.o"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/chrome/aggregate.o"
python3 ricebox/cozaic/test/abi/data/run.py --objects "$out/chrome"
python3 ricebox/cozaic/test/headers/make.py \
  --compiler "$out/bin/cozaic" --results "$out/headers-native"
python3 ricebox/cozaic/test/headers/compile_defines.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/headers/dep_target.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/headers/literal_file.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --elf-results "$out/elf"
python3 ricebox/cozaic/test/headers/undef.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --errno-results "$out/errno"
python3 ricebox/cozaic/test/headers/guards.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/compat"
python3 ricebox/cozaic/test/headers/conditions.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/headers/conditional_joins.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-join/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/conditional-joins"
python3 ricebox/cozaic/test/headers/include_roots.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-include-root/cozaic \
  --tail-baseline /path/to/pre-include-tail/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/include-roots"
python3 ricebox/cozaic/test/headers/word_preprocess.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-word-pp/cozaic \
  --long-baseline /path/to/pre-source-long/cozaic \
  --ll-baseline /path/to/pre-limits/cozaic --tokenizer /path/to/clang \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/source-numbers"
python3 ricebox/cozaic/test/headers/grouped_objects.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-borrowed-groups/cozaic \
  --limits-baseline /path/to/pre-limits/cozaic \
  --format-baseline /path/to/pre-quoted-tails/cozaic \
  --tokenizer /path/to/clang --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/source-groups"
python3 ricebox/cozaic/test/headers/macros.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --header /path/to/unpacked/ricebox/root/usr/include/linux/iso_fs.h \
  --ftp-results "$out/ftp" --cpio-results "$out/cpio"
python3 ricebox/cozaic/test/headers/macro_splices.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --formal-baseline /path/to/pre-formals/cozaic \
  --body-baseline /path/to/pre-body-reference/cozaic \
  --results "$out/macro-splices"
python3 ricebox/cozaic/test/headers/phase2.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-phase2/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/phase2"
python3 ricebox/cozaic/test/headers/source_phases.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-source-phases/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/source-phases"
python3 ricebox/cozaic/test/headers/object_replacements.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-object-lists/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/object-replacements"
python3 ricebox/cozaic/test/headers/lp64_transport.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --typedef-baseline /path/to/pre-scalar-typedefs/cozaic \
  --half-baseline /path/to/pre-unsigned-short-transport/cozaic \
  --results "$out/lp64"
python3 ricebox/cozaic/test/headers/lp64_compare.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-compare"
python3 ricebox/cozaic/test/headers/lp64_truth.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-truth"
python3 ricebox/cozaic/test/headers/lp64_bitwise.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-bitwise"
python3 ricebox/cozaic/test/headers/lp64_addsub.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-addsub"
python3 ricebox/cozaic/test/headers/lp64_shift.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-shift"
python3 ricebox/cozaic/test/headers/lp64_multiply.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-multiply"
python3 ricebox/cozaic/test/headers/lp64_division.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-division"
python3 ricebox/cozaic/test/headers/lp64_literal_suffix.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --hex-baseline /path/to/pre-full-width-hex/cozaic --tokenizer /path/to/clang \
  --results "$out/lp64-literal-suffix"
python3 ricebox/cozaic/test/headers/lp64_long_long.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-long-long/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/lp64-long-long"
python3 ricebox/cozaic/test/headers/local_const.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-local-const/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/local-const"
python3 ricebox/cozaic/test/headers/qword_updates.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-updates/cozaic \
  --and-baseline /path/to/pre-qword-and/cozaic --tokenizer /path/to/clang \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/qword-updates"
python3 ricebox/cozaic/test/headers/width_casts.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-width-casts/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/width-casts"
python3 ricebox/cozaic/test/headers/builtin_ctz.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-ctz/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/ctz"
python3 ricebox/cozaic/test/headers/static_inline.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-static-inline/cozaic \
  --baseline-core /path/to/pre-static-inline/src/compiler.c \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/static-inline"
python3 ricebox/cozaic/test/headers/static_definitions.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-plain-static/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/static-definitions"
python3 ricebox/cozaic/test/headers/pointer_carrier.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-carrier/cozaic \
  --local-baseline /path/to/pre-local-pointer-carrier/cozaic \
  --uchar-baseline /path/to/pre-unsigned-char-pointer/cozaic \
  --mutable-baseline /path/to/pre-fixed-store/cozaic \
  --plain-baseline /path/to/pre-plain-char/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/pointer-carrier"
python3 ricebox/cozaic/test/headers/byte_index.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-byte-index/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/byte-index"
python3 ricebox/cozaic/test/headers/byte_offset.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-direct-byte-offset/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/byte-offset"
python3 ricebox/cozaic/test/headers/last_slash.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-last-slash/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/last-slash"
python3 ricebox/cozaic/test/headers/for_update.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-for-update/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/for-update"
python3 ricebox/cozaic/test/headers/plain_char.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-plain-char/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/plain-char"
python3 ricebox/cozaic/test/headers/slen.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-byte-cursors/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/slen"
python3 ricebox/cozaic/test/headers/string_arguments.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-string-arguments/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/string-arguments"
python3 ricebox/cozaic/test/headers/borrowed_callbacks.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-callbacks/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/borrowed-callbacks"
python3 ricebox/cozaic/test/headers/static_data.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-static-data/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/static-data"
python3 ricebox/cozaic/test/headers/mutable_results.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-mutable-result/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/mutable-results"
python3 ricebox/cozaic/test/headers/word_out.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-word-out/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/word-out"
python3 ricebox/cozaic/test/headers/mutable_local.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-mutable-local/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/mutable-local"
python3 ricebox/cozaic/test/headers/pointer_choice.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-choice/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-choice"
python3 ricebox/cozaic/test/headers/pointer_if.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-if/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-if"
python3 ricebox/cozaic/test/headers/pointer_assign.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-assign/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-assign"
python3 ricebox/cozaic/test/headers/local_byte_index.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-local-byte-index/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/local-byte-index"
python3 ricebox/cozaic/test/headers/qword_postfix.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-postfix/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/qword-postfix"
python3 ricebox/cozaic/test/headers/const_char_view.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-const-char-view/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/const-char-view"
python3 ricebox/cozaic/test/headers/char_view_offset.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-char-view-offset/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/char-view-offset"
python3 ricebox/cozaic/test/headers/qword_for_update.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-for-update/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/qword-for-update"
python3 ricebox/cozaic/test/headers/ld64_copy.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-ld64-copy/cozaic \
  --ld32-baseline /path/to/pre-ld32-copy/cozaic \
  --store-baseline /path/to/pre-fixed-store/cozaic \
  --half-baseline /path/to/pre-unsigned-short-transport/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/ld64-copy"
python3 ricebox/cozaic/test/headers/lp64_unary_sign.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-unary-sign"
COZAIC_WASM="$out/bin/cozaic.wasm" HEADER_NATIVE="$out/headers-native" \
  COMPAT_ORACLE_ARTIFACTS="$out/compat" FTP_ORACLE_ARTIFACTS="$out/ftp" \
  CPIO_ORACLE_ARTIFACTS="$out/cpio" \
  SPLICE_ORACLE_ARTIFACTS="$out/macro-splices" \
  PHASE2_ORACLE_ARTIFACTS="$out/phase2" \
  SOURCE_PHASE_ORACLE_ARTIFACTS="$out/source-phases" \
  OBJECT_REPLACEMENT_ORACLE_ARTIFACTS="$out/object-replacements" \
  FORMAL_JOIN_ARTIFACTS="$out/macro-splices/formal-joins" \
  BODY_JOIN_ARTIFACTS="$out/macro-splices/body-joins" \
  CONDITIONAL_JOIN_ARTIFACTS="$out/conditional-joins" \
  INCLUDE_ROOT_ARTIFACTS="$out/include-roots" \
  WORD_PREPROCESS_ARTIFACTS="$out/source-numbers" \
  GROUP_SOURCE_ARTIFACTS="$out/source-groups" \
  LP64_ORACLE_ARTIFACTS="$out/lp64" \
  LP64_COMPARE_ORACLE_ARTIFACTS="$out/lp64-compare" \
  LP64_TRUTH_ORACLE_ARTIFACTS="$out/lp64-truth" \
  LP64_BITWISE_ORACLE_ARTIFACTS="$out/lp64-bitwise" \
  LP64_ADDSUB_ORACLE_ARTIFACTS="$out/lp64-addsub" \
  LP64_SHIFT_ORACLE_ARTIFACTS="$out/lp64-shift" \
  LP64_MULTIPLY_ORACLE_ARTIFACTS="$out/lp64-multiply" \
  LP64_DIVISION_ORACLE_ARTIFACTS="$out/lp64-division" \
  LP64_LITERAL_ORACLE_ARTIFACTS="$out/lp64-literal-suffix" \
  LOCAL_CONST_ORACLE_ARTIFACTS="$out/local-const" \
  QWORD_UPDATES_ORACLE_ARTIFACTS="$out/qword-updates" \
  WIDTH_CASTS_ORACLE_ARTIFACTS="$out/width-casts" \
  CTZ_ORACLE_ARTIFACTS="$out/ctz" \
  STATIC_INLINE_ORACLE_ARTIFACTS="$out/static-inline" \
  STATIC_DEFINITIONS_ORACLE_ARTIFACTS="$out/static-definitions" \
  POINTER_CARRIER_ORACLE_ARTIFACTS="$out/pointer-carrier" \
  BYTE_INDEX_ORACLE_ARTIFACTS="$out/byte-index" \
  BYTE_OFFSET_ORACLE_ARTIFACTS="$out/byte-offset" \
  LAST_SLASH_ORACLE_ARTIFACTS="$out/last-slash" \
  FOR_UPDATE_ORACLE_ARTIFACTS="$out/for-update" \
  PLAIN_CHAR_ORACLE_ARTIFACTS="$out/plain-char" \
  SLEN_ORACLE_ARTIFACTS="$out/slen" STRING_ARGUMENT_ORACLE_ARTIFACTS="$out/string-arguments" \
  BORROWED_CALLBACK_ORACLE_ARTIFACTS="$out/borrowed-callbacks" \
  STATIC_DATA_ORACLE_ARTIFACTS="$out/static-data" \
  MUTABLE_RESULT_ORACLE_ARTIFACTS="$out/mutable-results" \
  WORD_OUT_ORACLE_ARTIFACTS="$out/word-out" \
  MUTABLE_LOCAL_ORACLE_ARTIFACTS="$out/mutable-local" \
  POINTER_CHOICE_ORACLE_ARTIFACTS="$out/pointer-choice" \
  POINTER_IF_ORACLE_ARTIFACTS="$out/pointer-if" \
  POINTER_ASSIGN_ORACLE_ARTIFACTS="$out/pointer-assign" \
  LOCAL_BYTE_INDEX_ORACLE_ARTIFACTS="$out/local-byte-index" \
  QWORD_POSTFIX_ORACLE_ARTIFACTS="$out/qword-postfix" \
  CONST_CHAR_VIEW_ORACLE_ARTIFACTS="$out/const-char-view" \
  QWORD_FOR_UPDATE_ORACLE_ARTIFACTS="$out/qword-for-update" \
  CHAR_VIEW_OFFSET_ORACLE_ARTIFACTS="$out/char-view-offset" \
  LD64_COPY_ORACLE_ARTIFACTS="$out/ld64-copy" \
  LP64_LONG_LONG_ORACLE_ARTIFACTS="$out/lp64-long-long" \
  LP64_UNARY_ORACLE_ARTIFACTS="$out/lp64-unary-sign" \
  ELF_ORACLE_ARTIFACTS="$out/elf" ERRNO_ORACLE_ARTIFACTS="$out/errno" \
  OUT_DIR="$out/headers-web" \
  node ricebox/cozaic/test/headers/chrome.cjs
```

Both header test entries audit the emitted x86-64 ET_REL objects for six
ordinary language fixtures. The shared test reads ELF symbol ranges,
storage and relocation fields directly and uses GNU objdump to decode
instructions inside those ranges. It checks selected current lowering
shapes: octal immediates and masks, signed byte materialization, enum
values without enumerator storage, signed/unsigned divide and shift,
full-width scalar transport and width conversion, and
exact PLT32/GOTPCREL call and load sites. For example, `037777777777` is
`2^32-1`, and shifting `0xfffffff0` right by three gives `0xfffffffe`
under the pinned signed profile but `0x1ffffffe` as unsigned. A four-byte
PC-relative operand starting at `P` is relative to `P+4` when executed,
so the audit checks that its relocation uses addend `-4`. The native
entry builds three valid source edits that change a value or signedness and
must be rejected by the shape audit.

The linked fixture checks and pinned GCC/Make tests independently check
behavior. The opcode checks do not require whole-object golden bytes,
GCC's instruction sequence, or optimal code; update the local shape
expectation when an independently verified equivalent lowering replaces it.

The native driver admits one source per invocation: `-c input.c`,
optional `-o output.o`, and `-MMD` with optional `-MF file.d`. With
`-MMD`, `-MT build/final.o` (or `-MTbuild/final.o`) names the target
in the generated Make rule, not the file to write. For instance, with
`-o stage.o -MMD -MT build/final.o`, the CLI writes `stage.o` and
`stage.d`; the rule begins with `build/final.o:`. Only one literal,
non-hidden `.o` target needing no Make quoting is admitted. Repeated
`-MT`, Make expressions, whitespace, `#` and `-MQ` are not supported.
Default targets and prerequisites keep their existing escaping.

`-I dir` or `-Idir` adds one explicit user include directory inside the
project. This option requires the source to be a named leaf in the
current directory, not a path to a source in another directory or stdin.
An angle include looks only there. A quoted include looks beside the
including file first, and tries `dir` only if the first path is absent.
For instance, with `-I inc`, `<h.h>` and `"inc/h.h"` from the root
resolve to the same file, while `"h.h"` first tries the root's `h.h`.
An empty file is present; provider, path, and capacity errors do not
trigger a retry. There is no directory search beyond these bounds,
system-header classification, or implicit path. Without `-I`, angle
includes are still refused.
A literal include name can follow spaces and block comments. Its suffix
may contain spaces, block comments, and a final line comment.

The browser test Worker accepts optional `includeRoot: "inc"` for the
same logical project root in its supplied file map. The shared native
and Wasm core own resolution; the owners only answer precise file
requests. Configured map keys must be strings and their source views
must have unshared backing buffers. Neither mode opens paths outside
the explicitly provided project. This is not a browser UI integration
or a claim to compile all the ordinary C types in the standard
headers. The untouched pinned musl `features.h`, `bits/alltypes.h`
(empty and the `stdint.h` request list) and complete `stdint.h`
preprocess in the tested C11 profiles. The latter includes
`WCHAR_MAX`/`WCHAR_MIN` and the existing `*_C` paste macros.
The complete pinned `limits.h` also works in the tested base and
POSIX C11 profiles. Independent clients use all six long and
long-long bounds in preprocessing conditions and in ordinary scalar
compilation, with linked value checks and header dependency replay.
The complete pinned `inttypes.h` and its 55 two-token format macros
preprocess in the explicit C11 LP64 profile, with all 256 macro slots
in use. The reference fixture supplies missing C11/strict-mode names
at the root; it does not add implicit Cozaic predefines. Adjacent
quoted tokens remain separate preprocessing tokens. This is not
ordinary C string typing, concatenation or code generation.

A source object macro can borrow the original spelling of one
contiguous hexadecimal token with 1 to 16 digits and one `L`/`l`,
one same-case `LL`/`ll`, or the existing unsigned long-long suffix
in either supported order.
The replacement is not evaluated at definition. The existing
preprocessing condition and ordinary C literal consumers keep their
own limits. This suffix admission does not widen grouped number spellings, `-D`, or
ordinary C wide literals.

`-DNAME`
sets a macro to `1`; `-DNAME=INTEGER` (also `-D NAME=INTEGER`) supplies
one integer replacement token and `-DNAME=` supplies an empty replacement.
They seed the same bounded macro table as source definitions. `-UNAME` or
`-U NAME` removes a name, if present. The driver folds these flags in
their given order before the first file is read. In source, `#undef NAME`
updates the same map for later use, including when read from a header.
There are no implicit compiler macros. Other replacement lists and
conflicting redefinitions without removal are rejected. The sidecar lists the
root source and the local headers actually read, not the flags. If a Make
recipe stores `CPPFLAGS` in a file, that recipe needs an explicit file
prerequisite to rebuild when the flags change.
The first ABI gate covers 32-bit integer / unsigned / void functions,
up to sixteen scalar arguments (six registers plus ordered stack slots),
external function calls, SysV stack alignment and nonvolatile registers.
Ordinary C integer literals admit decimal, octal and hexadecimal within
the existing nonnegative payload range up to `UINT32_MAX`. Without
`L`, an explicit `U` or a nondecimal value above `INT_MAX` gives
`unsigned int`; unsuffixed decimal must still fit `int`.
One explicit `L` makes a `long`; same-case `LL` or `ll` makes
a `long long`. One `U`/`u` before or after selects the corresponding
unsigned type. These suffixes apply to expression literals; signs
remain operators. Hexadecimal literals with one of those wide suffixes
can carry all 64 bits using at most 16 digits when above UINT32_MAX.
Without `U`, the hexadecimal high-bit case selects the unsigned type
of the same rank; lower wide values select the signed type. This does not
add larger decimal/octal/unsuffixed magnitudes, wide data initializers,
or a wider enum or array expression grammar, and is separate from
preprocessing-condition evaluation. Octal flags from the
complete pinned `bits/fcntl.h` work through the existing quoted
include, not system header discovery.
Ordinary unprefixed character constants also accept the C11 simple
escapes and one octal or hexadecimal escape in the byte range. They
produce a signed 32-bit `int` on the pinned x86-64 profile, including
negative values for bytes 128–255. The existing direct ASCII forms
remain accepted. Conditions use the same spelling decoder with their
existing raw-byte, wide-literal and value-demand rules. Prefixed,
multi-character and universal-escape literals remain outside ordinary
C, and this does not add any macro replacement grammar.
One file-scope `typedef` declarator can name `int`, `unsigned int`,
`long`, `unsigned long`, `long long`, `unsigned long long`, or an
earlier scalar typedef. The admitted sign-first and optional trailing
`int` spellings name the same identity at each rank. File-scope scalar typedefs can also record distinct
signed/unsigned `char` and `short` types, including alias chains.
Separate from the bounded unsigned-short transport below, these
are typedef-only identities. None of the narrow types is admitted
for casts or aggregate fields, and there are no narrow arithmetic
promotions or plain `char` scalar objects. The complete pinned
`stdint.h` now compiles a real client using its existing-width
`uint32_t`, `uint64_t` and integer constant macros, with unchanged
32/64-bit SysV behavior. This is not compilation of every client.
Uses of the existing value aliases
resolve only declarations that precede them. Identical redeclarations
are allowed, and the 48-entry ordinary typedef table is shared with
the existing pair aliases; struct tags are separate. Block typedefs,
shadowing, pointer/array declarators and other integer types are outside
this subset. Typedef spelling does not change the generated ABI.

File-scope `static` definitions, with optional `inline` after
`static`, use the existing scalar
integer and void function ABI. Calls must see the definition, including
self calls from its body. The compiler emits an out-of-line body and a
local ELF function symbol; it patches same-file direct calls without
publishing local relocations. Two object files may retain different
definitions with the same local spelling, with or without an independent
public definition of that name. This admits the unchanged scalar
`rotl` and `small` definitions from Ricebox's zoxide source,
not the whole source file. Other `inline` arrangements, static objects,
local-function prototypes or redeclarations, aggregate signatures,
and function pointers are outside that linkage slice. No inlining
or unused-body elimination is guaranteed.

A file-scope fixed-arity function other than `main` can declare an opaque
parameter `const char *`, `const unsigned char *` or `unsigned char *`
in the existing public declaration and `static` definition forms,
including `static inline`. The two unsigned-char identities also
accept a visible scalar typedef for `unsigned char` in the same
position. These are distinct pointers, not new narrow integer
value types or implicit pointer conversions. A parameter can be forwarded to an
exactly matching parameter of a named function with a visible declaration.
The same SysV eight-byte carrier works through registers and stack,
independently of the compiler host, without giving the pointer an integer
rank or conversion. A native caller can supply a real pointer or null for
forwarding. Outside the scoped byte cases below, there is no pointer
literal, standalone dereference or arithmetic, comparison, assignment,
other pointer declarator or pointer result.

An initialized automatic mutable unsigned-char pointer may be rebound
by one complete standalone `ID = E;` statement, where the bare name
is not a formal and the existing RHS produces the same exact pointer
type. Evaluate the RHS once, then update only that binding. No pointer
value is exposed by the assignment; grouped targets, assignments
inside another expression, comma lists, loop headers, pointer casts,
pointee writes and implicit null or qualification conversions stay
outside this slice. A legitimate already typed null value can be
transported just like another exact value. Otter's real page fallback
now reaches its next independent byte-subscript refusal, not a
successful whole-`words_of` object.

A direct positional argument may add an exact `unsigned int` or
signed `long` byte offset to a bound const or mutable unsigned-char
pointer parameter. The already
visible function declaration must expect that exact pointer identity.
The compiler evaluates the index once; the caller provides live
same-array positions and the callee's required spans. Whole-argument
grouping of the offset, other pointer sinks, chained arithmetic and
derived builtin places remain refused. The `lower` loop uses the
unsigned offset; `last_slash` uses the signed offset. Negative positions
are defined only within the same array relative to the supplied base.

The third clause of `for` permits a comma-separated list of nonempty
discarded items. Each item completes before the next, and `continue`
starts at the first item. This does not add general comma expressions.
A complete update item can advance a directly bound `const unsigned char *`
parameter by an already resolved `int` or `unsigned int` constant leaf in
1…127 using `+=`. It changes the private parameter binding, not the
pointee. The caller must keep the resulting position in the same live
array or at one-past, and provide any span used later. This is not
a general assignment or pointer-valued expression. It closes the
original `eq` and `eqi` bodies with their existing helpers.

A complete update item can also use a bare postfix `x++` on a writable
nonparameter automatic `unsigned long`, including an existing typedef
or a binding declared by the for initializer. Only the named value is
updated, modulo 2^64; the old expression result is not exposed. The
normal backedge and `continue` execute it in item order; `break`,
`return` or a false test bypass it. This adds neither grouped/consumed
postfix, another rank, a formal, nor a for initializer or condition
operator. The original Otter marker-search loop now compiles with its
existing `starts` helper. The untouched `words_of` still first refuses
the distinct callback byte-view argument at 21:29 in the extracted
test unit.

A directly named `const char *` parameter supports `*p` as a
promoted signed `int` value. It reads one live byte; plain char is
signed on this target. No naked discarded read, writable or
addressable byte, computed pointer, `*p++` or general indirection is
added. In an ordinary discarded statement, direct `p++` may advance
that private parameter binding by one position. A comma may join only
more of these same postincrements, ending in a semicolon; it is not
a general comma expression and cannot include a copy. Positions must
stay within the same live array or at one-past, with no read at one-past.
The unmodified `same` body then works with ordinary live NUL-terminated
inputs, without requiring padding after the terminator.

An ordinary automatic declaration can initialize one named
`const unsigned char *` cursor, including the existing unsigned-char
typedef spelling. Its exact-type value can be initialized and passed
to visible matching formals. It cannot read its own initializer.
Explicit views from a named `const char *` parameter to `unsigned long`
or `const unsigned char *`, and from an `unsigned long` address
expression to the cursor type, preserve address bits in the pinned
x86-64 LP64 model. The integer-origin cast excludes direct literal
leaves; it is not a constant-expression, null or validity checker.
Two matching const unsigned-char byte pointers can be subtracted
when at least one is a named automatic cursor. The result is signed
`long`; defined execution requires a representable difference in
one live array, including valid one-past positions.

In a discarded ordinary statement, that automatic binding can
advance by the same 1…127 constant-leaf `+=` range. At most one
ordinary assignment to a writable named automatic integer scalar
may follow after a comma, and the semicolon must close both.
The assignment observes the updated home. No general pointer
assignments, cursor subscripts, additional pointer-return forms
or mixing with the old standalone copy or postincrement list.
The pristine `ricebox/toolchain/word.h` now compiles through a
quoted include, including its actual `slen`. The latter's pinned
contract requires valid address reconstruction and entire
initialized aligned 8-byte blocks covering the first NUL;
alignment alone does not grant access outside an allocation.

One unprefixed ordinary string token may be passed directly to a
visible same-position const char * parameter. Printable ASCII and C11
simple escapes are supported, not numeric escapes, concatenation, casts,
other pointer contexts or wider strings. The addressed read-only array
has static duration with exactly one terminal NUL; callers may not rely
on readable padding. The unchanged Otter line_described callback body
works through a test adapter with correctly typed inert readers. This
does not compile the complete Otter module.

A named function formal can borrow a compatible callback of type
void (*)(const unsigned char *, integer, integer), with the existing
32- or 64-bit integer ranks. It can call the callback only as a
complete bare statement. The typed caller supplies a live function
pointer. Cozaic does not yet form, forward, store, compare or cast
callback values. The dedicated mixed-object test dispatches bounded
line records using pristine word.h, and one target is the original
Otter line_described body behind a typed test wrapper. Neither
words_of nor general callback syntax is admitted.

A directly named const unsigned-char pointer parameter can be read as
a byte with an expression of type unsigned int inside square brackets.
The result is used only as the promoted int value (0–255), not a writable
or addressable object. The caller must supply a live byte at the selected
index, as in C; no bounds checks are added. The unchanged Ricebox
`skip_class` definition links against a pinned GCC caller, including nested
bracket classes and high bytes. Plain-char pointers do not gain
this subscript form. A grouped or computed base, subscript writes and general
pointer/array subscripting are outside this slice.

A bare initialized automatic mutable unsigned-char pointer can also be
indexed for its byte value with an exact `unsigned long` expression.
The existing index expression executes once, and the byte is then read
through the current live binding. This is a value-use slice, not
assignable or addressable indexing, arbitrary pointer arithmetic,
additional accepted pointer/index classes, or a runtime bounds
check. The unchanged Otter `words_of` reaches the separate
unsigned-long postfix increment refusal; it does not yet emit an object.

One fixed-width builtin effect accepts a pair of directly named
places as a whole discarded expression statement. For a load,
`__builtin_memcpy(&local, parameter, width)` initializes a mutable
local from an exact `const unsigned char *` parameter. For a store,
`__builtin_memcpy(parameter, &scalar, width)` writes through an
exact `unsigned char *` parameter from a by-value scalar
parameter. In both directions the scalar is `unsigned short`
with literal 2, `unsigned int` with literal 4, or `unsigned long`
with literal 8. The caller supplies at least that many live
readable or writable bytes, including at unaligned addresses.
No general address-taking, pointer result, computed length,
other width, arbitrary write or runtime copy library is admitted.
The exact `ld16`, `ld32`, `ld64`, `st16`, `st32` and `st64`
definitions use these same effects in the whole Ricebox `word.h`.

`unsigned short` can also be used as an unqualified uninitialized
automatic scalar and in a declared, exact same-type argument or
return (not `main`). It occupies a real two-byte object and uses
only the low 16 bits of its existing SysV argument/result carrier.
Initializers, casts, promotions, assignments, binary/unary operators,
for declarations and arbitrary value contexts for that type remain
outside this slice.

The opaque forwarding slice admits the unchanged `pp_macro_error` body with an
external test bridge, not the whole preprocessor module. The unchanged
`warn` definition from Ricebox's rg options also works with its helper
replaced by an exactly typed observation stub. The local function must
be defined before use; its direct call and ELF local symbol use the
existing internal-linkage route. This is not a build of all rg.
The unchanged Otter `first_line` with its ordinary `u8` typedef works
against a typed `say_n` observation stub. This does not include the
real `say_n` body, `put` or its `const void *` conversion.

One prefix `const` is supported on initialized automatic scalar integer
declarations in a block or `for` initializer. Every comma declarator
must initialize its object. Users can read those values through the
ordinary scalar operations, but cannot write through the qualified
binding. This does not add top-level parameter qualifiers, pointer/array or
aggregate qualification, const typedefs or integer constant expressions
from const objects. The scalar `lower8` and `zeros` routines from
Ricebox's `toolchain/word.h` compile with their unchanged definitions,
but compiling the whole header still needs pointer/memory/builtin
work. No constant folding or initializer elimination is implied.

The first LP64 corridor matches the `u64` and `i64` declarations
in Ricebox's `toolchain/word.h`. It admits their canonical spellings
with optional trailing `int` in nonarray automatic objects, function
signatures and arguments to prototyped calls. It handles initialization,
`=` and return, including implicit transfer between 32-bit `int` and
64-bit `long` in either signedness under the pinned GCC x86-64 rule.
Both word widths occupy one SysV INTEGER slot, but only the long
types transport all 64 bits and use eight aligned bytes per local
object. `long long` and `unsigned long long` use that same carrier
as `long` but have distinct, higher C ranks and distinct declaration
identities. The six equality and relational operators accept all
mixtures of the six scalar integer types. Rank and representable
range determine the common type; the result is still an `int`.
Both widths can
also be tested directly in `if`, `while`, `for`, `!`, logical
`&&`/`||`, and the test of an integer conditional expression.
For `?:` with integer arms, the usual arithmetic conversions determine
the result type; only the chosen arm is evaluated and converted.
Truth uses each operand's own width, with the existing short-circuit
order and void return behavior. A direct negated long statement
condition branches on the original value without producing a
temporary Boolean; value-producing and dword negations are unchanged.
Binary `& | ^ + - * / %` use that same integer common type and return it,
and unary `+ - ~` preserve the promoted operand's type. Unary plus
is an rvalue without extra target instructions. Unsigned arithmetic
wraps at the result width; signed results are specified only when
representable in their common type, as in C. Shifts take their
result type from the left, with a separately typed count in range.
Signed negative right shift is arithmetic on the pinned x86-64
profile. A wide shift with an in-range literal or enumerator
count uses no count register or value spill: zero leaves the
value alone, one uses the one-count encoding, and other counts
use an immediate. Dynamic and dword shifts retain the existing lowering.
Multiplication evaluates each operand once and returns the low word of
the converted product. The earlier multiplication fixture passes
`high` and `ONES` as parameters; the local-const fixture independently
checks the unchanged `lower8` definition.
Division and remainder use the signedness of the common type.
For a defined input, the quotient truncates toward zero and the
remainder is the dividend minus the quotient times the divisor.
Zero divisors and the signed minimum divided by minus one are not
defined for either operator. Negating the signed minimum is also
outside defined C. Modifiable automatic qword scalars (including
parameters) admit `^=`, `*=` and `&=` with an existing integer RHS.
Each uses the usual arithmetic conversions and produces the assigned
value of the LHS type, not an lvalue. The tests compile the unchanged
`mix` from `ricebox/you/src/zoxide.c` and the unchanged `line_in` and
its dependencies from `ricebox/toolchain/word.h`. The latter has
caller-supplied readable padding and ignores bytes beyond the logical
length. Other wide compound assignments and increments/decrements
remain unsupported.
Explicit scalar casts between an admitted 32-bit and an admitted
64-bit integer use the shared integer transfer rules. Widening uses
the source signedness; narrowing projects the low 32 bits, including
the pinned x86-64 GCC choice for out-of-range conversion to signed
`int`. A cross-width cast produces a value, not an lvalue.
The byte-cursor slice also uses an explicit signed `long` to
`unsigned long` view: same bits, unsigned modulo type, no lvalue.
Other same-width qword casts and out-of-profile literal payloads,
globals, arrays, aggregate fields and type spellings stay unsupported.

Direct, otherwise-unbound `__builtin_ctz(x)`, `__builtin_ctzll(x)`,
and `__builtin_clzll(x)`
each accept one admitted integer expression and evaluate it once.
`ctz` converts to `unsigned int`; the two long-long forms convert
to `unsigned long long`. The `ctz` forms count trailing zeros and
`clzll` counts leading zeros. All return `int` and require a nonzero
converted operand for a defined result. Ordinary declarations and
macro expansion still take precedence.
No other bit-count spellings, constant-expression forms or builtin
addresses are added. The unchanged extracted `tree_slot` and
`last_slash` definitions compile, not their whole headers.
For `last_slash`, positive lengths require at least `max(n,8)`
readable initialized bytes; zero length reads nothing.

Standalone file-scope enum definitions, anonymous or tagged, introduce
signed 32-bit `int` constants, not object types or linker symbols. Their
initializers
use a supported integer or one-byte character literal or an earlier
enumerator, with optional unary sign. A term can be one such atom
or exactly `(atom << atom)`. The shift count must be 0 through 31,
and the left atom alone determines whether the shift uses signed
validity or unsigned wrap. A flat `|` chain of these terms uses
32-bit C arithmetic conversions and must finally fit `int`.
Other parentheses, unparenthesized or chained shifts, right shift
and general integer constant expressions are not admitted here.
Without an initializer, the first value is zero and subsequent values
increment within `int`.
The constants follow ordinary lexical scope and can be used in scalar
expressions, literal global initializers and fixed local array lengths.
The separate, bounded file-scope tag namespace is shared with pair
structs; an enum tag records its kind but has no supported type use.
Forward or block-scope enum declarations, enum objects, parameters,
typedefs or casts, and general constant expressions are outside the
subset.
Explicit `(int)`, `(unsigned [int])`, and scalar-typedef casts
can reinterpret a previously supported 32-bit expression whose producer
already establishes the result word: literals, scalar loads or member
reads, unary/binary operations and increments/decrements. The cast
sets the type for consuming operations, evaluates its operand once and
is not an lvalue. It does not change the word on the pinned x86-64
profile. Direct call, assignment and conditional-expression results
are outside this cast corridor, as are pointer, wider, void and
aggregate conversions and scalar compound literals.
The shared preprocessor accepts nested quoted headers rooted beside the
source, `#pragma once`, and bounded object-like macros. A complete block
comment is a whitespace separator in ordinary source, directive operands
and macro definitions or invocations. Its internal newlines are consumed
with the comment. A `//` comment extends up to the next newline after
splicing.
A replacement
can be empty, one integer spelling of at most 15 bytes or, in a
source `#define`, one identifier of at most 63 bytes, one unprefixed
character spelling of at most 15 bytes, or a closed integer group
`(N)`, `(-N)`, or `(-N-M)`. Character replacements accept one printable
ASCII byte or a supported byte escape and keep the exact spelling.
Their value is the same signed byte as an ordinary character constant;
conditions reuse the validated byte. This admits the unmodified
default `arpa/ftp.h` record constants as a quoted include, not its
optional `FTP_NAMES` pointer/string tables, wide tokens or command-line
character definitions. One unprefixed double-quoted token of at most
15 spelling bytes is also supported in a source definition. Its payload
can contain unescaped printable ASCII, and only closed same-line trivia
may follow. Ordinary expansion and forward stringification preserve its
spelling; raw `#` and `##` still see the unexpanded argument. Such a
token is not an integer expression for `#if` or `#elif`. This admits
the full pinned `cpio.h` through a quoted include, with numeric
mode constants available to the compiler and the magic spelling to
preprocessing. It does not add C string code generation, escape
or prefix support for these definitions, or any archive operations.
Each grouped number may
borrow up to 24 bytes with the same optional `u`/`U` suffix. The two
operands must be separate preprocessing tokens: use `(-0xE -1)`
instead of `(-0xE-1)`. Forwarded stringification observes separator
locations, not their widths. In addition to the compact forms, one
source group of up to 128 logical bytes may start with a number
(optionally preceded by a single minus) and take one or two binary
`+` or `-` terms. Each later term can be a number or a delimited byte
or `L`-prefixed character token. The new form borrows the closed span
unchanged for ordinary expansion and uses the same conditional
parser when needed in `#if`/`#elif`. Grouped literal types and
arithmetic are not evaluated at definition. This does not broaden
ordinary C literal types, operators, or ABI. A bounded group that
contains an identifier term can also use multiplication and the
spelled long suffixes needed by the tested limit macros. Resolve
each identifier only when the group is expanded. The terminal must
be one nonempty integer spelling or an ordinary unbound identifier.
The latter survives as a token in ordinary preprocessing and is zero
in a condition. Empty, operator, quoted, function, grouped and
recursive name terminals, other operators, repeated signs, nested
parentheses and grouped command-line
macros remain outside this lane. Definition, `defined`, and raw
`#`/`##` do not resolve these names. A rejected named expansion may
leave a progressive prefix observable to raw `pp_size`, but it
never becomes ready or publishes an object or dependency file.
A bounded source replacement can also borrow one identifier followed
by one unprefixed unescaped ASCII string token (at most 15 spelling
bytes), with the same 128-byte logical span limit. The first token
can resolve at use to an existing source string or an ordinary
unbound name, including through a current alias. Unsupported terminals
reject only on use; the fixed trailing string makes the replacement
invalid in a condition. This preserves raw and forwarded spellings,
including necessary token separation, without composing a C string.
The span contains one identifier and one string preprocessing token.
A source definition
can also contain exactly one of the eleven C11 `<iso646.h>` operator
spellings: `&`, `|`, `^`, `~`, `!`, `&&`, `||`, `!=`, `&=`, `|=`, or `^=`.
The complete pinned header works through a quoted include.
Conditions use their existing grammar, so compound assignment
is still rejected there. Other punctuation replacements, lists
and command-line operators are unsupported. An identifier
alias follows the current explicit
macro table when used in ordinary source or `#if`/`#elif`, not when
defined. An undefined or first repeated identifier survives in the
ordinary output and becomes zero in a condition. The `defined`
operator observes the named binding without following it. This does
not introduce implicit predefines, `_Pragma`, or command-line aliases.
Function-macro argument prescan and rescan also accept aliases that
end in a plain integer, supported group, one supported quoted token or
operator, empty replacement, or ordinary identifier unbound in the
current explicit macro table. Unknown double-underscore and
underscore-uppercase names and cycles still reject there. A one-token
alias to a function macro is admitted in ordinary source and rescan
only when its target is enabled and its complete invocation is in
the same token cursor (same logical source line at top level).
A source object replacement that starts with an identifier followed by
`(` uses the shared replacement-token plan. Its body may contain
further tokens. The identifier is resolved at use, and the same-cursor
rescan expands any call using the current definitions. Recursive
references to an active object or alias retain their spelling and stay
ineligible for expansion. Redefinitions in this form compare token
spellings and the presence of separators. It uses the existing limits
of 160 body tokens, 32 expansion levels and the shared paste plan.
The pinned `linux/pmu.h` preprocesses all seven ioctl request macros.
`PMU_IOC_SLEEP` also compiles as an ordinary scalar expression.
Bare aliases to function macros, calls crossing rescan cursors, and
object replacement lists and function-macro alias destinations in
conditions are unsupported. Raw
spelling for `#` and `##` is not eagerly followed; a genuine paste
creates a new token for rescan.
The table holds at most 256 simultaneous bindings, including explicit
native seeds and source definitions. The CLI still accepts at most
128 `-D` or `-U` options. A source name borrows bytes from the current
translation unit's input arena after trigraph conversion and line splicing. A command-line name borrows
the CLI's original argument bytes, not its normalized scratch buffer.
The complete pinned musl `bits/errno.h` constant table, including all
three aliases, works as a quoted file. This does not add system-header
search or the public `<errno.h>` pointer interface.
Ordinary repeated include guards using `#ifndef NAME`, `#define NAME`,
and `#endif` work. `#if`, `#ifdef` and `#ifndef` nest up to 64
groups per file. They admit `#elif` before a single optional `#else`.
After a branch succeeds, later tests in that group are not evaluated;
nested tests under an inactive arm are also ignored. Groups never
extend into an included file. A directive starts at the first token of
its preprocessing line. Either `#` or `%:` can introduce the directive,
and comments may precede or follow the marker. A bare marker followed
by trivia is a null directive.

Each root or included file is validated before it can request another
include. The preprocessor translates all nine C17 trigraphs and removes
backslash-LF or backslash-CRLF pairs, including pairs whose backslash came
from a trigraph. It then recognizes comments and finds the longest
preprocessing token at each token boundary. A splice can join identifiers,
preprocessing numbers, punctuators, literal contents and comment
delimiters. The scanner preserves the source spelling of universal
character names within identifiers and preprocessing numbers. Diagnostics
and Worker source locations refer to the original physical file, line and
byte column. File limits count physical input bytes. This input profile
uses ASCII with LF or CRLF. It diagnoses NUL, other byte encodings, lone
CR, terminal splices, and unclosed block comments. The driver accepts an
ordinary final line at EOF.

The full pinned `event2/keyvalq_struct.h` preprocesses. Code generation
for its pointer-and-structure declarations remains outside the current
subset.
Inactive groups do not request includes or expand ordinary text.
The browser harness supplies an explicit map of file bytes;
it does not grant a virtual filesystem or invoke the Linux CLI. The
standalone ABI harness also checks the raw compiler buffer entry point.

The C11 conditional-expression subset is for feature flags and version
gates: `defined name` or `defined(name)`, integers, fixed-width
character constants, defined and undefined identifier replacement,
parentheses, unary `!` / `+` / `-` / `~`,
arithmetic `*` / `/` / `%` / `+` / `-`, shifts, relational, equality,
bitwise `&` / `^` / `|`, logical `&&` / `||`, and C11 `?:`.
Empty replacements disappear; remaining
undefined identifiers are zero. Decimal, octal and hexadecimal literals
with C11 integer suffixes are supported **inside conditions**. The target
preprocessor evaluates signed/unsigned 64-bit values and rejects decimal
literals above signed range without `U`, and values above unsigned range.
A character literal here is one printable ASCII character or C11
simple, octal, or hexadecimal escape. The fixed x86-64 profile
interprets an ordinary literal as a signed byte and an `L`-prefixed
literal as a signed 32-bit `wchar_t` code unit, independent of the
host compiler's ABI. Thus `'\xff'` is `-1`, `L'\xff'` is `255`,
and `L'\xffffffff'` is `-1`.
Unsigned arithmetic wraps at 64 bits. A live overflow or division
by zero rejects at its operator. Both signed `INTMAX_MIN / -1`
and `INTMAX_MIN % -1` reject (their quotient is unrepresentable).
This does not extend the language compiled from ordinary source text, or
the existing bounded syntax of replacement macros. Parentheses,
unary operators and choices share a nesting limit of 64. A
short-circuited logical or choice operand is still parsed and can
produce syntax or expansion errors, but its arithmetic is not
evaluated. In `?:`, both arm types determine the result type and
only the selected arm supplies the value. Bitwise operands are
not short-circuited by the bitwise operator.
The reference test reads actual Ricebox Wayland and pinned musl,
Zstd, zlib, curses, OpenSSL, Linux UAPI, ALSA, and GCC condition lines;
it does not claim to compile their complete sources.

In ordinary active source text, source-defined function macros accept
zero to eight named parameters and one optional ISO C11 variadic pack.
A bare name is not expanded. A parenthesized invocation separates the
named arguments at depth zero and retains the original commas in the
pack. With a named parameter, `F(7,)` supplies an empty pack, but
`F(7)` omits it and is rejected. `V()` for a variadic-only macro
supplies an empty pack. `__VA_ARGS__` refers to that pack only in a
variadic replacement. The expander expands each used argument or pack
once, substitutes its tokens, and rescans the result.
This includes calls formed by putting a function-name argument before
parentheses in the replacement. Self-references are left unexpanded in
their disabled contexts; a copied disabled token stays ineligible.
The admitted definitions and invocations fit within one preprocessing
line, which can contain block comments spanning several physical lines.
Repeated definitions must be byte-identical after the name in the
logical source. Function
macros can be tested for presence but not called in the `#if` grammar or
defined with `-D`. Invocations that cross the end of a replacement list
into its surrounding source are rejected. The condition subset and
ordinary object macro bounds remain unchanged.

In a function macro replacement, `#parameter` (or `%:parameter`)
produces one ordinary string-literal preprocessing token from the
unexpanded argument. A wrapper may expand through ordinary substitution
before stringifying. The same rule applies to `#__VA_ARGS__` and
preserves its separating commas. The string has no surrounding
whitespace, one space per internal run of whitespace/comments, and
quotes/backslashes in embedded literals escaped. An operator without
a parameter or a standalone backslash in rendered input is rejected.
The generated token maps to the invocation, not to new source columns.
This is shared preprocessing support, not C string-value code generation.

Pairs and three-operand chains of `##` (or `%:%:`) in function
macro replacements paste only facing tokens of the unexpanded
operands. An empty argument is an identity; all-empty operands produce
no token. Reduction is left to right, matching the pinned GCC;
each intermediate must be one ASCII preprocessing token.
It then enters ordinary replacement rescan: the result may be a
macro name, but a generated `##` token is not a new paste site.
Literal prefixes are recognized in preprocessing mode, without
adding string-value code generation. Up to eight disjoint sites
or chains may occur in one definition. Longer chains, object-macro
pasting, and direct `#`/`##` composition are unsupported in this slice.

Writable and const 32-bit external data use ELF object symbols and
GOT-relative references. Definitions require an explicit integer literal.
The tests link GCC and Cozaic definitions and references in both
directions, in an ordinary PIE and a shared library.

Tagged or typedef structures of exactly two `int` / `unsigned` members
occupy one SysV integer eightbyte. Register and stack calls, return, local
assignment and member access are tested both directions with GCC.

This does not implement implicit system-header search, GNU named or omitted
variadic arguments, GNU comma elision, C23 `__VA_OPT__`,
`u`/`U`-prefixed or multi-character literals, universal character names,
GNU omitted-middle `?:`, and comma expressions in conditions;
alternate execution character sets, signed-char flags, or
`-fshort-wchar` are not supported.
`#elifdef`/`#elifndef` and recursive includes
(including guarded cycles) are also unsupported. General preprocessing, general aggregate ABI,
tentative/array data definitions, assembly mode `-S`, linking, and C++
also remain outside this slice.

The narrow `-E -P` mode emits preprocessed source from the same state
machine with the same ordered `-D` and `-U` options. Its standard-input form requires
`-x c -`; standard input cannot request other files. This promise covers
the admitted tokens, not GCC's exact whitespace or unimplemented directives.

### File-scope private dword data

An exact mutable file-scope `static int` or `static unsigned int`,
including a visible scalar typedef of the same type, has one local
object in `.data`. An uninitialized tentative form starts at zero;
repeated compatible tentatives keep the same object, and at most one
explicit initializer supplies its value. Initializers use the existing
scalar constant subset. Uses have ordinary local shadowing and require
a preceding declaration. The supported declarations do not combine
different linkage spellings or allow static const, arrays, function
prototypes, wider data or a general C initializer. The generated ELF
symbol is local; the incumbent public GOT and readonly paths are
unchanged. See
[File-scope private dword data](LOWER-BOUND.md#file-scope-private-dword-data).
