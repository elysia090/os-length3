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

For the C2 exit gate, set `c2_before` to the Cozaic binary from
`bb73ad6b` and `reference_root` to the pinned GCC 16.2/Make 4.4.1
sysroot. Pass the generated results directory to the header Worker
runner with `CPP_ORACLE_ARTIFACTS`. Earlier feature-slice tests
that assert the old preprocessing refusal boundaries use their
corresponding historical binaries.

Use `c3_before` for the binary from `ac84bf99` when running the C3
integer tests. The Worker runner accepts their manifest through
`INTEGER_ORACLE_ARTIFACTS`. Earlier integer-slice tests that assert
historical refusal boundaries use the binary from the corresponding
slice.

On x86-64 Linux with a C11 compiler and GNU Make/binutils, build to a
separate output directory. Clang with the wasm32 target and wasm-ld also
build the import-free browser compiler. These are build and reference
test tools; neither compiler artifact invokes a system compiler.

```sh
out="$(mktemp -d)"
WASI_SDK=/path/to/wasi-sdk sh ricebox/cozaic/build.sh "$out/bin"
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/run.py \
  --cozaic "$out/bin/cozaic" --header --report "$out/abi"
python3 ricebox/cozaic/test/cli/test_cli.py --core ricebox/cozaic/src/c_x86_64_elf.c
sh ricebox/cozaic/test/abi/stack/run.sh "$out/bin/cozaic"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/bin/cozaic"
python3 ricebox/cozaic/test/abi/data/run.py --compiler "$out/bin/cozaic"
COZAIC_WASM="$out/bin/cozaic.wasm" COZAIC_CLI="$out/bin/cozaic" OUT_DIR="$out/chrome" \
  node ricebox/cozaic/test/browser/chrome_elf_abi.cjs ricebox/cozaic/test/abi/fixture/core.c \
  ricebox/cozaic/test/abi/fixture/peer.c ricebox/cozaic/test/abi/stack/stack.c \
  ricebox/cozaic/test/abi/data/consume.c ricebox/cozaic/test/abi/data/define.c \
  ricebox/cozaic/test/abi/pair/aggregate.c
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/link_objects.py \
  --objects "$out/chrome" --report "$out/browser-abi"
sh ricebox/cozaic/test/abi/stack/run.sh "$out/chrome/stack.o"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/chrome/aggregate.o"
python3 ricebox/cozaic/test/abi/data/run.py --objects "$out/chrome"
python3 ricebox/cozaic/test/headers/make_dependency_rebuilds.py \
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
python3 ricebox/cozaic/test/headers/include_guards.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/compat"
python3 ricebox/cozaic/test/headers/pp_conditions.py \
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
python3 ricebox/cozaic/test/headers/pp_macro_regression.py \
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
python3 ricebox/cozaic/test/headers/pp_expansion_and_includes.py \
  --compiler "$out/bin/cozaic" --baseline "$c2_before" \
  --reference-root "$reference_root" --results "$out/cpp"
python3 ricebox/cozaic/test/headers/integer_model.py \
  --compiler "$out/bin/cozaic" --baseline "$c3_before" \
  --reference-root "$reference_root" --results "$out/integer-model"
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
  node ricebox/cozaic/test/headers/chrome_worker_regression.cjs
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

### Preprocessing and dependency files

The native driver accepts one input for `-c` or `-E -P`. Object output
can use `-o file.o`. Either `-MD` or `-MMD` produces the Make sidecar
and accepts `-MF file.d` and one literal `-MT target.o`. Settings and
macro spellings do not appear as prerequisites. `-E -P -x c -` reads
standard input without a file provider.

`-I dir` and `--sysroot dir` each take one project-relative directory.
With either option, use a source leaf in the working directory.
Quoted names are looked up beside the including file, under `-I`,
then under the sysroot's `usr/include`. Angle names use the last two
steps. Each canonical path is registered once, and only a definite
absence advances the search. `-MD` lists all resolved paths.
`-MMD` lists the root and paths reached outside system include
chains. Native file and output alias checks cover every loaded file.
The Worker accepts `includeRoot` and `sysroot` with the same directory
names in its explicit file map.

`--target=x86_64-linux-musl` selects the strict hosted C17 preprocessing
environment. The Worker selects it with `targetProfile: "x86_64-linux-musl"`.
It supplies the standard version and hosted flags, the target's LP64,
integer and character facts, and the standard location and time macros.
`__FILE__` uses the canonical provider name and `__LINE__` uses the
invocation's physical line unless `#line` changes the presumed location.
Diagnostics and source maps still use physical locations. Date and time
use the deterministic UTC epoch on both hosts. The target setting and the sysroot setting are independent.
The default invocation starts with an empty macro map and resolves
quoted headers beside the including file.

Native `-DNAME[=TOKENS]` and `-UNAME` apply in command-line order after
target setup and before the first file. A bare `-DNAME` supplies `1`,
and `-DNAME=` supplies an empty list. These options define object-like
macros and share the source definition and redefinition rules. The
CLI accepts up to 128 macro options.

### LP64 integer model

| Target type | Size and alignment |
| --- | --- |
| `_Bool`, `char`, `signed char`, `unsigned char` | 1 byte |
| `short`, `unsigned short` | 2 bytes |
| `int`, `unsigned int`, complete enum types | 4 bytes |
| `long`, `unsigned long`, `long long`, `unsigned long long` | 8 bytes |

Plain `char` is signed and keeps its own declaration identity. The
four 64-bit types share their width and preserve the distinct ranks
of `long` and `long long`. A complete enum uses the pinned GCC
representation, `int` when an enumerator is negative and `unsigned
int` otherwise. Enumerator constants themselves have type `int`.

Integer literals select the first representable C17 candidate
according to base and suffix. Decimal, octal and hexadecimal
magnitudes are checked across the full 64-bit range. Ordinary
character constants have type `int`. A single ordinary byte follows
the signed-byte convention. The target uses UTF-8 for ordinary
universal-character escapes and packs ordinary multicharacter
constants into the low four bytes. `L`, `u` and `U` character
constants use `int`, `unsigned short` and `unsigned int` respectively,
with the last unit used for a multicharacter spelling.

Integer promotions apply before arithmetic, with independent
promotions of the value and count for shifts. Arithmetic,
comparisons and the selected value of `?:` use the common C17
type. Truth observes the operand's own width. Converting to
`_Bool` produces zero or one from that truth value. Other
conversions use the source signedness for widening and the low
bits for narrowing on this target. The same rules apply to
casts, initializers, simple and compound assignments, and calls
and returns. Pre- and post-updates work at each integer width.

Automatic objects, fixed local integer arrays and file-scope
integer definitions use each type's natural width and alignment.
Integer specifiers can appear in any valid order. Scalar typedefs
preserve the underlying type and its rank, and complete enum tags
can be used for objects, casts, typedefs and signatures.
File-scope integer objects can use explicit initializers or
tentative definitions. Integer constants with file scope
use read-only storage when declared `const`; internal and external
definitions retain their ELF binding.

Fixed-arity SysV calls admit up to sixteen arguments in the
existing register and stack slots. Incoming narrow carrier values
are read at their declared width. Consuming a narrow return as
an integer value extends the declared byte or halfword.
Forwarding the same type may pass only its low bits.

Integer constant expressions use the typed ordinary expression
tree in enum initializers, file-scope integer initializers, array
bounds and `_Static_assert`. The evaluator takes the selected
branches and checks arithmetic at the promoted target width.
`sizeof` and `_Alignof` produce `unsigned long` values. The size of
an object or known array is derived from its type without executing
the operand. Arithmetic in ordinary run-time expressions uses
the target register operations. General declarators, variable
length arrays and floating-value semantics have their own scope.

File-scope `static` definitions, with optional `inline` after
`static`, use the existing scalar
integer and void function ABI. Calls must see the definition, including
self calls from its body. The compiler emits an out-of-line body and a
local ELF function symbol; it patches same-file direct calls without
publishing local relocations. Two object files may retain different
definitions with the same local spelling, with or without an independent
public definition of that name. This admits the unchanged scalar
`rotl` and `small` definitions from Ricebox's zoxide source,
not the whole source file. Other `inline` arrangements,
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
The result has unsigned-char type and promotes to an int in 0–255.
The caller must supply a live byte at the selected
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

The opaque forwarding slice admits the unchanged `pp_macro_error` body with an
external test bridge, not the whole preprocessor module. The unchanged
`warn` definition from Ricebox's rg options also works with its helper
replaced by an exactly typed observation stub. The local function must
be defined before use; its direct call and ELF local symbol use the
existing internal-linkage route. This is not a build of all rg.
The unchanged Otter `first_line` with its ordinary `u8` typedef works
against a typed `say_n` observation stub. This does not include the
real `say_n` body, `put` or its `const void *` conversion.

Initialized automatic `const` integer objects can be read through
the ordinary scalar operations. Their qualifiers forbid writes to
those objects. Integer constant expressions follow the C rules for
operands, so an ordinary automatic object remains an object reference.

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

### Preprocessing semantics and limits

Source intake translates the nine C17 trigraphs and removes backslash-LF
and backslash-CRLF pairs before recognizing comments or tokens. The
ASCII input profile preserves UCN spellings. Equivalent UCNs in macro
names have the same identity. Source coordinates count the original
physical bytes.

Object-like and function-like macros share one preprocessing-token
plan. Redefinition compares token spellings and separator presence in
the replacement, together with the macro kind and ordered parameters.
The comparison ignores leading and trailing trivia and the width of
each internal separator. A macro map change takes effect at the next
source token.

Ordinary argument uses are expanded within the argument before
substitution. The replacement is rescanned with subsequent tokens,
including across replacement lists and physical lines. A token
encountered while its macro is disabled stays ineligible in subsequent
scans. Stringification observes the unexpanded argument, collapses
whitespace and escapes embedded literal spellings. Token pasting joins
facing tokens left to right, handles empty arguments as placemarkers
and rescans the resulting token. Digraph spellings and combinations of
stringification and pasting use the same plans.

The same expander handles active `#if` and `#elif` expressions and
computed `#include` operands. `defined` examines the binding without
expanding its operand. The expression grammar includes C17 integer
suffixes, unary and binary operators including shifts, and `?:`.
Remaining identifiers become zero. Conditions use the target's
64-bit `intmax_t` and `uintmax_t` rules with short-circuit evaluation.
Supported character constants are single ASCII units and their simple,
octal and hexadecimal escapes, with signed byte, signed `L`, or
unsigned `u`/`U` interpretation. A computed include must produce one
quoted header name or a bracketed sequence. Literal header names
retain their spelling. All forms use the same rooted lookup. Only
active branches expand ordinary text or request files. Later `#elif`
operands are skipped once an arm has succeeded. Each input file owns
its conditional groups.

The limits are 256 simultaneous macros, 160 tokens per replacement,
16,384 live plan tokens, eight named parameters and a C17 variadic
pack, and 32 nested argument/paste substitutions. A macro with named
parameters and a pack requires a final argument even when it is empty. Ordinary object
chains can use all 256 bindings. Each expansion uses an 8,192-token
tape. A condition allows 128 expression nesting levels. Each file
allows 64 nested conditional groups. An invocation can read up to
64 distinct source files, with 16 active include frames, 256 KiB of
combined source storage and 128 KiB of expanded text. Include guards
and `#pragma once` work on reentry within those bounds.

The pinned musl `stdint.h` and `limits.h` are verified unmodified
with GCC 16.2 in C17 mode. Make 4.4.1 checks the selected identities,
no-op builds and one-header rebuilds. The same files and results are
replayed in the Chrome Worker. The backend remains a separately
bounded C implementation. GNU variadic extensions, C23 directives,
`_Pragma`, other execution encodings and implicit system directories
are outside this preprocessing profile.

Tagged or typedef structures of exactly two `int` / `unsigned` members
occupy one SysV integer eightbyte. Register and stack calls, return, local
assignment and member access are tested both directions with GCC.
