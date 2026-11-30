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
