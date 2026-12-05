# Design

Cozaic translates one C translation unit into a little-endian AMD64 ELF
relocatable object. It does not run the generated code. The native executable
and the browser module use the same C implementation to produce that object.

## Source map

| Path | Owns |
| --- | --- |
| [`src/driver/native/cli.c`](../src/driver/native/cli.c) | Linux arguments, request dispatch, diagnostics and coordination of object/depfile publication. |
| [`src/driver/native/source-files.inc`](../src/driver/native/source-files.inc) | Root-relative native file acquisition, bounded reads and classification of absence versus I/O failure. |
| [`src/driver/native/publish-outputs.inc`](../src/driver/native/publish-outputs.inc) | Output destination identity, staging, commit, rollback and cleanup shared by the native commands. |
| [`src/driver/native/link-and-archive.inc`](../src/driver/native/link-and-archive.inc) | Dispatch to an explicitly named GNU archiver or linker. |
| [`src/preprocess/`](../src/preprocess/) | File requests, source phases, macro bindings and rescan, conditional expressions, dependency identity and source locations. |
| [`src/lex/`](../src/lex/) | Bounded token spelling and character decoding shared by preprocessing and compilation. |
| [`src/compiler/`](../src/compiler/) | C parsing, type and binding rules, initializer and statement lowering, ELF construction. The private `.inc` files are included in `c-to-elf.c`. |
| [`src/compiler/x86-64/`](../src/compiler/x86-64/) | Instruction emission for records, calls, real and complex values, variable arrays, atomics and TLS. |
| [`src/compiler/elf64/records.inc`](../src/compiler/elf64/records.inc) | ELF64 section and symbol record encodings, bounded section-table writes. Object layout and publication remain in the compiler and host respectively. |
| [`runtime/atomic-objects.c`](../runtime/atomic-objects.c) | Target-side support for the generic atomic ABI and taking the address of atomic fence and flag functions. |
| [`test/browser/`](../test/browser/) | Test-only browser adapters and runners. They are not a second compiler. |

## One pipeline, two owners of file I/O

1. **Supply input.** The [preprocessor ABI](../src/preprocess/preprocess.h)
   returns `PP_NEED`, `PP_READY`, or `PP_ERROR`. On a request, the host
   supplies bounded bytes for the requested path or reports definite absence
   with `pp_miss` when a search can continue. A zero-length file is a
   successful feed. Native opens non-symlink project-relative source paths;
   unreadable or non-regular files are errors, not missing candidates.
   The Worker fixture has only an explicit file map. The core has no
   filesystem or subprocess access.
2. **Expand.** Intake handles trigraphs before line splicing. The preprocessor
   owns file identity, directive framing, replacement order and
   coordinates. It expands directly into `compiler_input()`, not into a
   second whole translation-unit buffer. A raw compiler call can start at
   this buffer with already-expanded text.
3. **Type and emit.** The [compiler ABI](../src/compiler/core.h) accepts the
   expanded length. The lexer constructs the token table; declaration and
   body processing resolve the types and bindings needed to emit x86-64
   instructions. Local call displacements are fixed up once body addresses
   are known. Symbols, sections and relocations give an ordinary ELF linker
   the remaining layout information.
4. **Publish.** A positive return is the length of the current object.
   The raw output buffer is reusable: an early error leaves old bytes,
   and a serialization overflow may write a prefix, but neither returns a
   new object. The Worker copies a successful span before transferring it.
   The CLI stages the object and optional depfile only after compilation
   succeeds. It checks input aliases and applies its publication and
   rollback rules; this is not a promise of crash-atomic multi-file writes.

## Representation invariants

- **Coordinates have an owner.** Source spans contain an exclusive
  expanded end and a packed file ID and logical offset. A literal span
  advances within that file; an expanded span refers to its source origin.
  Intake records removed or translated bytes so diagnostics can recover
  original locations, with a separate presumed-location state for `#line`.
  A backward query resumes from a physical block checkpoint carrying the
  next change-record offset. A transformation can cross a block boundary
  only from the previous block; at the checkpoint no record that starts
  in the new block has been consumed. Resuming need not sum the skipped
  blocks' record counts.
  File identity uses the canonical spelling with equality checked after
  lookup; a matching hash alone never identifies a file.
- **Tokens don't copy spelling.** A name or string token refers into the
  expanded buffer. A wide integer uses otherwise-unused bits of its
  12-byte token for its magnitude and has a distinct format flag. Site
  bits are 18/19/23 for compact/wide/large. The large budget requires
  23 bits because the EOF offset at exactly 4 MiB must also fit.
  These flags and offsets are implementation representations, not C types.
- **Macros share one rescan.** Raw text, replacement plans and argument
  spans feed the same replacement stream. Normal arguments expand in
  their own spans; stringification and paste take the required unexpanded
  tokens. A token observed with its binding disabled cannot become
  eligible just because rescanning moves to another context. Directives
  that change bindings run between rescans. Checked lookup and plan
  allocation are independent of the order of the Make dependency list.
- **Disjoint lifetimes share storage.** [Compile scratch](../src/compile-scratch.h)
  holds macro rescans, plan compaction offsets, or machine text. Neither
  preprocessing temporary is live when machine text occupies it; source
  bytes, locations, bindings and published output have separate storage.
  Published objects never borrow scratch.
- **Types and byte layout are separate.** LP64 ranks with the same width
  remain distinct C types. Promoted signedness determines comparisons and
  conversion, not the width of an incidental register. Object offsets,
  alignments and ABI carriers follow the target layout. The emitter keeps
  one evaluated lvalue for a read-modify-write and emits only the selected
  side of a short-circuit expression at runtime.
- **Size in memory is not size in the file.** An ordinary writable
  zero-initialized definition with no required initialized bytes can use
  `SHT_NOBITS` (`.bss`), reserving its aligned virtual range without
  serializing zero payload. TLS has separate layout and relocations.

## Host differences and measurement

The CLI owns filesystem reads, flags, dependency files and on-disk
publication. The Worker owns transfer and instance reuse. Inside the
common core, Wasm has a fixed-width spelling comparison for bounded spans,
a delimiter-proven simple-operand parser shortcut and freestanding memory
helpers. Native wide and large builds change capacities and index widths;
the Wasm build uses compact tables. These are not different target ABIs
or a fallback compiler. Parity tests compare the object bytes for matched
fixtures, not for every accepted C program or input size.

For a native/Worker comparison, match source bytes, the names supplied to
the core, the target, include search and TLS model. In particular:

- In the CLI, a hosted request with `-I` or `--sysroot` passes the
  project-relative source path. Without those options the CLI opens the
  source's containing directory and passes its leaf. The hosted Worker
  passes the supplied source name as-is. A name difference can change
  `__FILE__`, quoted includes and diagnostics without changing the core.
- The CLI exposes ordered hosted `-I`, `-D`/`-U` and `-nostdinc`.
  The hosted Wasm ABI can register multiple user directories, but the
  Worker fixture supplies one `includeRoot` and one `sysroot`. For a
  missing mapped include, it invokes `pp_miss` only when one of those
  options is set. These are adapter choices, not filesystem privileges.
- `-MD`/`-MMD` format a Make file on the native side, with `-MMD`
  omitting system-only prerequisites. The Worker returns the dependency
  names in an array without that formatting or filter. The Worker returns
  exact expanded text, whereas `-E -P` ends nonempty output with a newline.
  Only successful objects cross either publication boundary.

A local proof can show which bytes, values or fixup sites must be observed
under a stated model. It does not predict a CPU time or Chrome time.
[Work bounds](../LOWER-BOUND.md) state the assumptions; the
[reproduction guide](reproduce.md) separates resident core, preprocessing
and fresh-process measurements. [Coverage](c17-coverage.md) separates C
and ABI claims from resource budgets and driver policy.
