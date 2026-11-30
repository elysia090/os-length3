# Shared build tools

`build.sh SOURCE.c OUTPUT` builds a freestanding, static x86-64 Linux
executable. The C sources share a small set of headers for Linux system
calls, basic types, output and an arena. They do not link a C library.

From the repository root:

```sh
sh ricebox/toolchain/build.sh ricebox/muk/src/muk.c target/muk
```

Use a C compiler that targets x86-64 Linux and create the output directory
first. Pass `CC` to select the compiler. These tools are not used by the guest
at runtime.

## Verification boundary

Compilation and static linking remain separate: on Alpine GCC the
compile-phase stack protector must see a normal compilation, while
`-nostdlib` belongs to linking with the helpers supplied by these sources.
The toolchain checks each finished ELF for the existing binary/ABI
contract. Distribution owns package selection, caching and publication;
none of this inspection is part of a guest or compiler execution path.

With the existing GNU binutils text-report interface, define each check
as a predicate over report records. A positive witness is an OR over
matching records; a forbidden witness is the same OR followed by
negation. Substitute `(ORᵣ f₁(r), …, ORᵣ fₖ(r)) = ORᵣ (f₁(r), …, fₖ(r))`,
with componentwise OR, to compute all predicates for the disassembly together, and
likewise for the headers and symbols, then apply the same ordered
diagnostics. The executable-stack test also carries one previous-line
bit to preserve the old `grep -A1` boundary. An unexamined candidate
record may contain a forbidden witness, for example a TLS instruction
or a named undefined symbol, so a successful check needs to account for
every relevant record in this model. One traversal per report suffices.

The shell waits for each inspector's status before parsing its output;
it does not use a pipeline that could treat partial inspector output as
success. This is a scan bound for the two existing reports, not a lower
bound on compiler processes, byte reads, or wall time.

The paired build witness uses Muk, You's two programs and Otter, each
with host GCC 14.2.0 and the pinned Ricebox GCC 16.2.0. Within each
compiler, all four output ELFs are byte-identical before and after.
In the host Muk witness, `e8 73 fe ff ff` calls `__stack_chk_fail` in
the 65,456-byte executable, and the same ELF reaches the distribution
builder's manifest. The two inspector invocations are unchanged; their
external filter invocations go from eleven (ten grep, one awk) to two
(both awk). Early-exiting grep invocations were not necessarily full
scans. This count is not an end-to-end speed measurement.

```sh
python3 ricebox/toolchain/test/build.py
# For exact before/after artifacts and filter counts, also supply
# --baseline /path/to/old/build.sh and --reference-root /path/to/unpacked/root
```

The fixture also exercises both inspectors returning an error after
valid-looking output, the existing order of diagnostics, and Otter's
real command behavior.

## Package tools

The local npm build scripts also share the TypeScript package emitter here.
It is build-only; it is not included in the generated packages.
