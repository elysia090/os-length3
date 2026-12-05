# Cozaic

Cozaic targets hosted C17 on Linux x86-64 musl. The native and WebAssembly
builds both produce ELF relocatable objects. Consumers link those objects
and run the resulting ELF natively or through Ricebox's Linux runtime.
Cozaic is an independent compiler prototype.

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


## Source layout

| Path | Responsibility |
| --- | --- |
| [src/cli.c](src/cli.c) | Native process, filesystem and object/dependency publication. |
| [src/preprocess/](src/preprocess/) | File and include orchestration, macro plans and conditional expressions. |
| [src/lex/](src/lex/) | Raw token spelling and character decoding shared by preprocessing and the compiler. |
| [src/compiler/](src/compiler/) | C parsing, lowering and x86-64 ELF output. The .inc files are private to the compiler translation unit. |
| [runtime/](runtime/) | AMD64 runtime support for the generic atomic ABI and atomic flag and fence functions. |

Build the native CLI, import-free WebAssembly module and target atomic
runtime object through [build.sh](build.sh).
The [verification guide](test/README.md) covers the CLI, GCC/Make and ABI
oracles, the real Chrome Workers, and the historical baselines. Cozaic does
not choose a guest runtime or fall back to a system compiler.

### Native self-compilation

[The native bootstrap test](test/abi/README.md#native-bootstrap) compiles
every native translation unit with Cozaic, links with pinned Linux
startup objects, musl and GNU ld, then repeats using the resulting
compiler. The two passes must emit identical objects, dependency files
and executables. GCC or Clang can build the initial seed as usual;
neither compiles source during the two bootstrap stages. This tests a
native fixed point, not a faster distribution binary or a Wasm
code-generation backend.

## Supported surface

### Preprocessing and dependency files

The native driver accepts one input for `-c` or `-E -P`. Object output
can use `-o file.o`. Either `-MD` or `-MMD` produces the Make sidecar
and accepts `-MF file.d` and one literal `-MT target.o`. Settings and
macro spellings do not appear as prerequisites. `-E -P -x c -` reads
standard input without a file provider.

`-I dir` and `--sysroot dir` take project-relative directories. The
default profile allows one `-I` and takes a source leaf in the working
directory. The hosted profile takes a canonical project-relative source
path and allows up to 16 `-I` options in order (512 bytes of stored
directory prefixes in total), including `-I.` for the project root.
Hosted `-nostdinc` suppresses compiler-owned headers and the sysroot's
standard search directory; explicitly listed `-I` directories still work. Leading `./` and
`../` in a hosted quoted project include resolve from the including
file's directory within the project root. Native file reads use
non-symlink path components.
Quoted names are looked up beside the including file, under the ordered
`-I` directories, then among compiler-owned headers and under the sysroot's
`usr/include`. Angle names omit the including file's directory. Each canonical path is registered once, and only a definite
absence advances the search. `-MD` lists all resolved paths.
`-MMD` lists the root and paths reached outside system include
chains. Native file and output alias checks cover every loaded file.
The Worker accepts `includeRoot` and `sysroot` with the same directory
names in its explicit file map.

`--target=x86_64-linux-musl` selects the hosted C17 compiler and
preprocessing environment. The Worker selects it with `targetProfile: "x86_64-linux-musl"`.
It supplies the standard version and hosted flags, the target's LP64,
integer and character facts, and the standard location and time macros.
`__FILE__` uses the canonical provider name and `__LINE__` uses the
invocation's physical line unless `#line` changes the presumed location.
Diagnostics and source maps still use physical locations. Date and time
use the deterministic UTC epoch on both hosts. The target setting and the sysroot setting are independent.
The default invocation starts with an empty macro map and resolves
quoted headers beside the including file. The hosted profile enables
atomic and complex types and supplies `stdatomic.h` and `tgmath.h`.
The compiler-owned headers are searched after the project directories
and before the sysroot. Dependency files list the source files read
from the project and sysroot.

Native `-DNAME[=TOKENS]` and `-UNAME` apply in command-line order after
target setup and before the first file. A bare `-DNAME` supplies `1`,
and `-DNAME=` supplies an empty list. These options define object-like
macros and share the source definition and redefinition rules. The
CLI accepts up to 128 macro options.

### GNU symbol visibility

Hosted C accepts `__attribute__((visibility("hidden")))` and
`visibility("default")` on file-scope declarations, including the
`__visibility__` spelling. Visibility follows a declaration to its
definition and is stored in ELF `st_other`. Conflicting explicit values,
unsupported visibility values, and other attributes are rejected. The
attribute does not change object layout, linkage, or calling convention.

### GNU function hints and packed layout

The hosted profile accepts the file-scope function hints `noinline`,
`malloc` and `alloc_size`, including their double-underscore spellings.
The allocation hints require a pointer result; one or two indices in
`alloc_size` name integer parameters, starting from one. Cozaic has no
inliner and does not assume allocator aliasing or size facts. Hints on
objects, parameters, members, and local declarations are rejected.

`struct __attribute__((packed)) Tag { ... }` (and the equivalent union
or `__packed__` spelling) sets member alignment to one without changing
element types or widths. Admitted members are non-atomic integers and
arrays of such integers, including a trailing flexible array. Bit-fields,
explicit member alignment and atomic-qualified packed objects are outside
this subset. Ordinary enclosing records can contain packed members and
be accessed through pointers.

A fixed packed record follows the usual AMD64 value ABI: size beyond two
eightbytes or a member offset incompatible with natural alignment requires
the memory class; otherwise the ordinary lane classes apply. Value
transport for nested packed or flexible packed objects is rejected rather
than guessed. Unknown GNU attributes are never skipped.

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
A translation unit can declare 1,023 file-scope enumerators.
File-scope integer objects can use explicit initializers or
tentative definitions. Integer constants with file scope
use read-only storage when declared `const`; internal and external
definitions retain their ELF binding.
Ordinary writable definitions with a zero representation and no
initializer relocation use ELF `.bss` without writing a zero payload.
This includes tentative definitions, block-scope statics, and supported
explicit zero initializers. `.bss` has its own checked virtual layout;
combined sizes including alignment must fit in 32 bits. Extern declarations
remain undefined, read-only objects keep their read-only sections, and TLS
retains its separate layout. The material storage limits still apply to
a buffered initializer that first needs nonzero bits or a relocation.

Fixed-arity SysV calls admit up to 127 arguments in the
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
the target register operations.

### Ordinary memory and callbacks

Declarators share the same type rules in definitions, parameters,
typedefs, casts and type names. They support nested object and
function pointers, fixed multidimensional arrays, function results
that are pointers, and outer array and function parameter adjustment.
File and block scopes use their own ordinary identifier bindings.
Top-level parameter qualifiers apply to the parameter's local object.
A visible block-scope prototype resolves to the same ELF symbol as
its file-scope declaration.

Array and function designators decay in value contexts. Address-of,
subscript, dereference and assignment preserve the object type and
its qualifiers. Pointer arithmetic uses the full element size.
Subtracting compatible pointers produces a signed LP64 element
distance. Ordered comparisons require compatible pointed-to object
types, including differently qualified versions of `void`. They do not
allow mixed `void` and other object pointees or function pointees.
Conversions cover null pointer constants, object and qualified void
pointers, qualification at the pointed-to level,
explicit integer address conversions and pointer truth. Compound
assignment and prefix/postfix updates evaluate the target once.

Fixed arrays support inferred outer bounds, multidimensional brace
elision, array designators, and string initialization. Automatic and
file-scope definitions use natural alignment. Ordinary and UTF-8
strings use character bytes, UTF-16 strings use unsigned halfwords,
and UTF-32 and wide strings use target dwords. Adjacent spellings
concatenate before the terminal zero, including when an unprefixed
piece joins a wide string. String objects have static duration.

Direct and indirect calls use the AMD64 System V ABI with up to 127
arguments. Integers and pointers use general registers. Real
`float` and `double` use SSE registers, and `long double` uses the
target's 80-bit format and x87 return register. Decimal and hexadecimal
constants round to their target format in both the native and browser
compiler. The real types support arithmetic, comparisons, conversion,
initialization and object and record layout.

Record arguments share the integer and SSE register sets with scalars.
If either set cannot carry the full record, the caller places the entire
argument on its ABI-aligned stack area. Larger record results use the
caller-provided return buffer. Variadic and unprototyped calls use the
default argument promotions and pass the vector register count in
`%al`. The pinned musl `stdarg.h` uses the ABI `va_list` and the
compiler's `va_start`, `va_arg`, `va_copy` and `va_end` builtins.
Identifier-list definitions receive the promoted types at the call
boundary and bind their parameters at the declared types. Each
definition also supplies the implicit static `const char[]` object
`__func__`.

The three complex types use consecutive real and imaginary components.
AMD64 passes the float and double forms in the appropriate SSE lanes
and returns long double complex in two x87 registers. The target's
`libgcc.a` supplies the full-range complex multiplication and division
helpers. Include that archive when explicitly linking an object that
uses those helpers.

The object compiler accepts up to 1,024 derived types, 256 function
signatures, 512 file-scope typedef names and 1,024 file-scope object type completions. Declarators
support 63 nested parenthesized groups together with 12 pointer
modifiers. The logical declarator depth budget is 96 including its
innermost shape. Record declarations have a depth budget of 64 and
initializers have a separate budget of 48. The default profile holds
128 function and 128 data symbols. The hosted profile holds 4,096 of
each, with the name indices growing as declarations arrive. One initializer has up to
4,096 entries. An output can hold 2,048 static
address relocations and 160 KiB of initialized array data. The
fixed portion of the automatic frame remains bounded at 32 KiB.
A function can hold 511 live block bindings in addition to its parameters.
It supports 127 nested blocks with a leaf statement. The statement
nesting budget is separate from initializer and declarator budgets.

### Linkage and thread storage

Local addresses use PC-relative relocations, and externally bound
code and data use the PLT and GOT. Static pointer initializers carry
ELF address relocations and byte addends. Read-only objects with
address relocations use `.data.rel.ro`.

Hosted `_Atomic` supports ordinary loads and assignments, compound
updates, and the generic operations in `stdatomic.h`. Aligned 1-, 2-,
4-, and 8-byte objects use AMD64 instructions. The compiler gives
loads, stores, and read-modify-write operations sequentially consistent ordering. Larger or
less-aligned objects use the generic atomic ABI and shared locks.
Link `cozaic-atomics.o` from the build directory when using that ABI or
taking the address of a standard atomic fence or flag function.

File-scope and block static `_Thread_local` definitions use ELF TLS
symbols and `.tdata` or `.tbss`. Compile with
`-ftls-model=global-dynamic|local-dynamic|initial-exec|local-exec`.
The import-free compiler exposes the selection through
`compiler_set_tls_model`. The default is global-dynamic.
Local-dynamic addresses resolve within the defining module.
Initial-exec uses the loader's startup TLS allocation, and local-exec
uses the executable's fixed offsets.

Use an explicit path to GNU `ar` or `ld` for the native link stage.

```sh
cozaic --archive "$tools/ar" -o libwork.a work.o
cozaic --link "$tools/ld" -static -o app \
  "$crt/crt1.o" "$crt/crti.o" main.o libwork.a "$runtime/libc.a" "$crt/crtn.o"
```

The driver also accepts `-shared`, `-pie` and `-r` for shared objects,
PIE executables and relocatable links. Pass explicit CRT and library
inputs in link order. Linker options include `--dynamic-linker`,
`--soname`, `-rpath` and archive grouping. Publication occurs after the
tool exits successfully and the output format has been checked.
Use `--version-script FILE` to pass a literal version script as a
link prerequisite. The output must be distinct from the script.

The authentic 2-, 4- and 8-byte copies in the unchanged `word.h`
use one width-matched load or store for the discarded
`__builtin_memcpy` form. The caller supplies the live input or output
span. The record reader fixture joins the real header with an
independent callback client and provider. The oracle also tests all
17 fixed arities, every integer pointee width, nested and designated
arrays, all five string encodings, and writable and read-only ELF
address relocations.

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

### Objects and execution

The Linux x86-64 layout follows natural member alignment and tail
padding for structs, and overlapping member storage for unions.
Integer bit-fields use their declared allocation unit, including
zero-width separators, and keep the declared signedness through
integer promotion. Anonymous struct and union members participate
in lookup and designations. A flexible array keeps its member offset
when a caller provides a larger object. `sizeof`, `_Alignof` and the
pinned GCC spelling `__builtin_offsetof` share the same layout.
[System V AMD64 layout rules](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex)

Record assignments and aggregate initialization use the layout's
exact byte ranges. Brace elision follows the current subobject and
designators can select nested members and array elements. The plan
handles reselection of a union and replaces earlier address
relocations when their storage is overwritten. Compound literals
have block or file duration according to their source scope.
File definitions and block `static` objects retain stable storage
and alignment. Block `extern` declarations retain the linked symbol
and their lexical visibility. File and local type specifiers accept
interleaved storage, qualifiers and alignment. The compiler can
choose the linked definition of an external inline function.

The variable-length array profile covers integer, real floating-point,
pointer and record elements with complete object types, including multidimensional
parameters and typedefs. Bounds are evaluated once at their scope,
and size, indexing and pointer differences read the captured stride.
Variable arrays occupy aligned stack storage that unwinds on
normal scope exit, loop jumps and `goto`. Cases and labels restrict
entry into a variably modified scope. The compiler supports `do`,
`switch`, labels, `goto` and `_Generic` alongside the existing
expression and statement rules. A switch uses ordered branches,
and generic selection evaluates its selected expression.

A translation unit admits 96 record types and 1,536 members.
A function has up to 384 captured runtime extents and 384 variably
modified bindings, 256 labels, 1,024 gotos and 1,024 live switch cases.
Requested alignments are powers of two up to 32 KiB. The object gate
exchanges record definitions between GCC and Cozaic through pointers,
checks both static and PIE links, and tests all 441 admitted positive
bit-field widths across the integer and enum bases.

### Preprocessing semantics and limits

Source intake translates the nine C17 trigraphs and removes backslash-LF
and backslash-CRLF pairs before recognizing comments or tokens. The
hosted profile accepts UTF-8 and universal character names in identifiers
and literals. Equivalent identifier spellings share a binding and an ELF
symbol name. Source coordinates count the original physical bytes.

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
Character constants use the target's byte and wide encodings, including
universal names and multicharacter constants. A computed include must produce one
quoted header name or a bracketed sequence. Literal header names
retain their spelling. All forms use the same rooted lookup. Only
active branches expand ordinary text or request files. Later `#elif`
operands are skipped once an arm has succeeded. Each input file owns
its conditional groups.

The limits are 256 simultaneous macros, 160 tokens per replacement,
16,384 live plan tokens, 127 named parameters and a C17 variadic
pack, and 32 nested argument/paste substitutions. A macro with named
parameters and a pack requires a final argument even when it is empty. Ordinary object
chains can use all 256 bindings. Each expansion uses an 8,192-token
tape. A condition allows 128 expression nesting levels. Each file
allows 64 nested conditional groups. An invocation can read up to
64 distinct source files, with 16 active include frames, 256 KiB of
combined source storage and 128 KiB of expanded text. Include guards
and `#pragma once` work on reentry within those bounds. Direct pragmas
and `_Pragma` share dispatch after the operator's macro rescan. The
compiler keeps separate floating-point operations and reads the
hardware floating-point environment at execution time.
The compact hosted profile raises the combined source budget to 1 MiB,
the per-file budget to 768 KiB, and the live macro count to 4,352.
Hosted compilation keeps token separators and physical source locations
while discarding comment text. Preprocess-only requests retain comments.

The opt-in native wide build (`COZAIC_NATIVE_PROFILE=wide`) admits
16 MiB of combined source, at most 12 MiB per file, and 384 KiB of
expanded text. The wide input pool has a stable address so macro and
source-location references survive header ingestion. The wide build
also admits 32,768 source-map spans, a 131,072-row
compiler token table, 192 record types, 512 function types, 256 KiB
of fixed automatic storage per generated function, and 448 KiB of
machine text. The default native build, ordinary entry point and
browser still use 128 KiB of expanded text and a 48,000-row compiler
token table. The compact hosted profile still has 8,192 source-map
spans. The same passes and ELF format serve both hosts. These are
translation resource limits, not different C semantics.

The wide hosted mode also admits up to 255 planned rows for a
function-like replacement. A longer object-like replacement with no
identifiers or paste operators can borrow its validated, immutable
spelling without occupying Plan rows. The preprocessor replays its
tokens through the usual rescan with the invocation's source location.
The total Plan pool, expansion tape and compact limits are unchanged.

The explicit native large build (`COZAIC_NATIVE_PROFILE=large`) keeps
the wide raw source limits but allows 4 MiB of hosted expanded text,
4 MiB of staged machine code, and 4 MiB of final ELF. These are separate
limits. Source locations and tokens have one row per possible expanded
byte, plus a separate EOF token. The location needs 23 bits so that
EOF at exactly 4 MiB fits; a token remains 12 bytes. The larger type
tables have 1,536 derived types, 2,048 function types, and 384 record
types. Their IDs remain below the first qualifier bit. The larger
reserves are zero-initialized native storage and do not change the
compact, wide or Wasm builds. An unmodified SQLite amalgamation is a
[reproducible native test](test/perf/native-projects.md#sqlite-3541).

The pinned musl `stdint.h` and `limits.h` are verified unmodified
with GCC 16.2 in C17 mode. Make 4.4.1 checks the selected identities,
no-op builds and one-header rebuilds. The same files and results are
replayed in the Chrome Worker. Translation budgets and the hosted
library checks are documented in [test/README.md](test/README.md).

Tagged or typedef structures of exactly two `int` / `unsigned` members
occupy one SysV integer eightbyte. Register and stack calls, return, local
assignment and member access are tested both directions with GCC.
