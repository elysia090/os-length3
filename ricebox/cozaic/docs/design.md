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
| [`src/compiler/`](../src/compiler/) | The C language: tokens, names, types, records, constants, declarations, initializers, expressions and statements. It builds one typed tree per function and knows no instruction. `compile.c` runs a translation unit from tokens to object. |
| [`src/compiler/x86-64/`](../src/compiler/x86-64/) | Everything that knows the machine. See [Code generation](#code-generation). |
| [`src/compiler/elf/object.c`](../src/compiler/elf/object.c) | Sections, symbols, relocations and the bounded writes of the finished object. |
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
3. **Type, then emit.** The [compiler ABI](../src/compiler/core.h) accepts
   the expanded length. The lexer constructs the token table. Each function
   definition is parsed into a tree, translated to x86-64 instructions, and
   the tree is dropped before the next one, except for a body that calls may
   take over ([Calls on the tree](#calls-on-the-tree)). Local call displacements are
   fixed up once body addresses are known. Symbols, sections and relocations
   give an ordinary ELF linker the remaining layout information.
4. **Publish.** A positive return is the length of the current object.
   The raw output buffer is reusable: an early error leaves old bytes,
   and a serialization overflow may write a prefix, but neither returns a
   new object. The Worker copies a successful span before transferring it.
   The CLI stages the object and optional depfile only after compilation
   succeeds. It checks input aliases and applies its publication and
   rollback rules; this is not a promise of crash-atomic multi-file writes,
   nor does it wait for the disk: an output can be made again.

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
  alignments and ABI carriers follow the target layout. A tree node states
  its type and every conversion, so the generator never consults the parser.
- **Size in memory is not size in the file.** An ordinary writable
  zero-initialized definition with no required initialized bytes can use
  `SHT_NOBITS` (`.bss`), reserving its aligned virtual range without
  serializing zero payload. TLS has separate layout and relocations.

## Calls on the tree

[`inline.c`](../src/compiler/inline.c) puts the bodies of local functions in
place of calls to them, on variables of their own.

- A short body without loops is one expression, so it can stand wherever the
  call stood. It is repeated at every call. The limit on its size weighs the
  call it saves against the instruction cache.
- A longer body that is named only once moves to that call as statements, if
  the call is always reached by its statement. The function itself then waits,
  and is translated only if something still names it.
- Effects keep their order from left to right, and two bodies in one expression
  never mix: what a body computes after an effect is held in its own variable.
- `noinline`, variadic functions, record parameters and results, and variables
  of run-time size keep the call. Functions that another unit could replace do
  too.

Afterwards, what a statement always does before the rest of it becomes a
statement of its own, because registers are chosen by the statement.

## Loops on the tree

Before any instruction is chosen, two passes use facts proved for sods. The
theorems speak of a step on an arbitrary state, so they hold for a lap of a
C loop as they do for a lap of machine code.

- [`slices.c`](../src/compiler/slices.c) computes a value that no lap changes
  once (`slice_run`), behind a first copy of the loop's test, so nothing runs
  that the loop would not have run.
- [`laps.c`](../src/compiler/laps.c) executes one lap on symbols. If each
  variable gains a fixed amount, or an amount that is itself such a variable,
  and so on up, it puts a statement before the loop that advances many laps by a
  formula (`tower_run`), also for a variable in memory at a fixed place
  (`cells_run`). Only the size of a table limits the degree. An inner loop of
  known count is more of the lap (`composed_run`). One whose count follows the
  outer lap is a formula too, so a nest of loops closes as a whole
  (`choose_add`). An exclusive or of evenly spaced numbers closes if their
  distance is zero or a power of two (`toggled_run`). Words
  stored or copied one after another become one string instruction. The loop
  stays as it was and runs what is left, so its end, its other exits and wrapped
  arithmetic need no case of their own.

## Code generation

A function passes through three steps. Each is linear in the size of its
tree, except that ranges and jumps settle by repetition: a pass that changes
nothing is the last.

1. **Decide where variables live** ([`allocate.c`](../src/compiler/x86-64/allocate.c)).
   One walk in emission order notes every mention of a scalar, with an
   estimate of how often it runs: eight times as often inside a loop, half as
   often on one side of a choice. [`ranges.c`](../src/compiler/x86-64/ranges.c)
   follows each read back to the definitions that reach it, which gives the
   exact places where the value is alive (`related_run`, `housed_write`). Uses
   that share no value become separate variables. Those with the most uses per
   place choose first: a call-clobbered register if no call falls in the range,
   else a preserved one, else the frame. A variable may put out lighter ones,
   and a preserved register is saved only if its variables together repay that.
   Values in the frame that are never alive together share a place there, except
   where a call such as `setjmp` may return a second time.
   A variable whose address is taken, or that is volatile or atomic, stays in
   memory, because something else can observe it there. Objects are addressed
   from the stack pointer, so `rbp` holds variables too, unless the stack
   pointer moves in the body or the caller's stack must be found.
2. **Emit from pending operands** ([`lower.c`](../src/compiler/x86-64/lower.c),
   [`operand.c`](../src/compiler/x86-64/operand.c)). Evaluating a node yields
   an operand, not an instruction: a constant, a register, an address
   `base + index * scale + offset`, or the object at one. Nothing is loaded
   until an instruction needs it, and that instruction takes the constant or
   the memory operand itself. [`known.c`](../src/compiler/x86-64/known.c)
   follows every instruction and notes which register still equals which
   place, and what the flags say about a result. A load, extension, copy or
   test that such a claim makes idle is not emitted (`justified_run`); where
   paths meet, the claims common to all of them remain (`meet_run`). A choice
   between two cheap values without effects computes both (`early_choice`).
   Conditions become flags and branches directly;
   a 0 or 1 is made only when the value is stored or computed with. Where
   paths divide, both ways restore the same placement of temporaries.
   `integer.c`, `real.c`, `complex.c`, `atomic.c` and `call.c` hold the
   operations on each kind of value; `call.c` owns the System V rules.
3. **Settle distances** ([`encode.c`](../src/compiler/x86-64/encode.c)).
   When the body ends, branches to jumps go to the final target, unreached
   jumps disappear, the rest take their short form where the target is near,
   and a function that needs no frame loses its prologue. Sizes only shrink,
   so the repetition ends.

Each step applies to every function. No source pattern, function name or
library has a path of its own.

## Host differences and measurement

The CLI owns filesystem reads, flags, dependency files and on-disk
publication. The Worker owns transfer and instance reuse. Inside the
common core, Wasm has a fixed-width spelling comparison for bounded spans,
and freestanding memory helpers. Native wide and large builds change capacities and index widths;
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
