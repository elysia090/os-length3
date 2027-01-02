# C17 coverage

Cozaic targets hosted C17 for Linux x86-64 musl. Each row lists behavior
exercised by a checked-in oracle, not an exhaustive standard chapter.
The explicitly selected hosted target is the relevant entry point.
The narrower raw and native modes without that target are not substitutes
for a hosted conformance test.

| Area | Exercised surface | Oracle |
| --- | --- | --- |
| Source and preprocessing | Trigraphs, logical lines and physical coordinates, UCN identifiers, include search, guards, conditional expressions, object and function macros, variadic arguments, stringification, paste and rescanning. | [Source phases](../test/preprocess/source-phases.py), [expansion and includes](../test/preprocess/expansion-and-includes.py), [macro arity](../test/preprocess/macro-arity.py). |
| Scalar and object semantics | LP64 literals, conversions, enums, short circuit, typed pointers, fixed arrays, brace elision and designations, struct/union layout, anonymous members, bit-fields and flexible member offsets. | [Random programs](../test/random/generate.py), [accepted and rejected units](../test/language/check.py), [ordinary memory](../test/language/ordinary-memory.py), [object execution](../test/language/object-execution.py). |
| Scope, storage and control | Compound literals, block and file declarations, `_Generic`, VLA declarations and scope exit, loops, switch, labels and `goto`. | [Object execution](../test/language/object-execution.py), [declarator depth](../test/language/declarator-depth.py), [block depth](../test/language/block-depth.py). |
| Calls and object ABI | Direct and indirect calls, register and stack carriers, promoted identifier-list and variadic calls, mixed record arguments and results, narrow return values, relocations and TLS. | [Mixed SysV calls](../test/abi/sysv-calls.py), [call arity](../test/abi/call-arity.py), [ELF inspection](../test/abi/README.md). |
| Numeric facilities and standard headers | `float`, `double`, 80-bit `long double` and complex types, type-generic math, and scalar and generic atomics. The hosted fixture includes all 29 standard headers with the pinned musl root. | [Numeric facilities](../test/abi/numeric-facilities.py). |
| Translation limits | One combined program exercises the 22 C17 minimum-translation-limit categories. | [Combined limit witness](../test/language/translation-limits.py). |
| Real source and build integration | Stock zlib Make compile/archive targets, a selective header rebuild, static/shared outputs and an inih verifier. A native wide build compiles all of its own translation units twice. | [Hosted release](../test/abi/hosted-release.py), [native bootstrap](../test/abi/native-bootstrap.py). |

## Target and driver boundaries

- The target is LP64 with 8-bit bytes, signed plain `char`, 16-bit
  `short`, 32-bit `int` and 64-bit `long`, `long long` and pointers.
  Integer rank is distinct from storage width. The AMD64 System V ABI
  supplies object alignment, argument carriers and TLS conventions.
  The tests use an independent GCC object as caller and as callee.
- The compiler supplies selected `stdatomic.h` and `tgmath.h` headers.
  The sysroot supplies the rest of the hosted library and headers.
  Larger or less-aligned atomic objects use the generic runtime ABI;
  include the built `cozaic-atomics.o` for that path. Full-range complex
  multiplication and division may require the target's `libgcc.a`.
- GNU extensions are explicit and bounded, not a general GCC mode.
  Supported subsets include symbol visibility, function hints, and
  packed records with non-atomic integer elements. Packed bit-fields,
  explicit alignment on packed members, and by-value transport of
  nested packed or flexible packed objects are outside that extension
  subset. Unknown attributes are rejected. See
  [visibility](../test/abi/symbol-visibility.py) and
  [packed records](../test/abi/packed-records.py).
- The CLI accepts one translation unit. Its supported workflows are
  `-c`, `-E -P`, an explicit `--archive` or `--link` tool, and a
  Make sidecar with `-MD` or `-MMD`. The latter omits system-only
  prerequisites. Only one literal `-MT` object target is supported.
  `-nostdinc` disables hosted standard directories, not explicit
  `-I` directories. There is no general GCC option, assembler-output,
  startup-object discovery or implicit library-selection contract.
- These fixtures do not establish exhaustive C17 diagnostics or
  standard-library conformance, arbitrary GNU extensions, other target
  ABIs, or equal generated-program performance.

## Capacity is a separate input limit

These are **hosted** profile ceilings, not guaranteed admission for
every source within a single size bound. Token, arena and table budgets
apply independently.

| Capacity | Compact native and Wasm | Wide native | Large native |
| --- | ---: | ---: | ---: |
| Physical input, combined / single file | 1 MiB / 768 KiB | 16 MiB / 12 MiB | 16 MiB / 12 MiB |
| Expanded input | 128 KiB | 384 KiB | 4 MiB |
| Token rows | 48,000 | 131,072 | 4 MiB + one EOF row |
| Live macro bindings | 4,352 | 16,384 | 16,384 |
| Tokens of one macro body | 160 | 1,024 | 1,024 |
| Tokens of all macro bodies | 16,384 | 57,344 | 57,344 |
| Staged machine text | 384 KiB | 448 KiB | 4 MiB |
| Final ELF buffer | 512 KiB | 512 KiB | 4 MiB |

The hosted modes share a 64-file table, at most 16 active include
frames, and call and macro argument bounds.
The actual constants and guards live in
[`preprocess.c`](../src/preprocess/preprocess.c),
[`macros.h`](../src/preprocess/macros.h),
[`macros.c`](../src/preprocess/macros.c),
[`core.h`](../src/compiler/core.h),
[`base.h`](../src/compiler/base.h) and
[`compile-scratch.h`](../src/compile-scratch.h). The
[wide-source check](../test/preprocess/wide-source.py) and
[SQLite harness](../test/perf/sqlite-amalgamation.py) verify specific
native size boundaries. A native large result is not a browser result.
