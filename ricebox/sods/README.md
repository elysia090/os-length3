# Sods

Sods translates x86-64 instructions to WebAssembly. The CPU semantics belong to
the generated Wasm. The host instantiates modules and transports bytes.

The first runnable target is a static ELF process. The machine target is a
different contract: a real Linux kernel owns its system calls, processes and
filesystem. A user-mode system call adapter is not a way to boot a kernel.

- `src/` goes from ELF admission (`elf.c`), through instruction decoding and
  graph construction (`x86.c`, `translate.c`, `starts.c`), to integer
  and flag semantics (`integer.c`) and Wasm module assembly (`module.c`,
  `wasm.h`). Guest stack operations and CALL/RET share
  `calls.c`; `targets.c` identifies a statically justified register-JMP
  target. `process.c` owns the initial stack and memory checks. `syscall.c`
  emits one process service, shared by the module's syscall sites.
  `stos.c` emits scalar and repeated string stores against those same mappings.
- [`test/`](test/README.md) holds independent guest inputs, including the exact
  real distribution programs the user-mode engine must eventually run.
- `make check` builds the translator and compares guest output and process status.
  Use Linux/x86-64 for the native oracle, GNU as/ld/timeout, Node with Wasm tail calls,
  and Clang with its wasm-ld linker (tested with WASI SDK 34). Set
  `WASM_CC=/path/to/clang` if needed. By default the build writes outside
  this directory, to `../../target/sods`; override `BUILD` if desired.

The first profile accepts small immutable AMD64 `ET_EXEC` and static PIE
ELF files. For PIE, the mapped in-image dynamic table must identify a PIE
with no external interpreter, needed libraries or TLS segment. The loader
biases the mappings, entry and PHDR values, but **does not apply or walk
the guest's relocations**. The guest startup code operates on the original data.
It lowers register moves, scalar integer arithmetic and TEST, sign extension
of the accumulator (CWDE/CDQE) or a 32-bit register/memory source (MOVSXD),
alignment NOPs, direct branches (all
16 condition codes, with either short or near displacement), and
32/64-bit MOV and LEA with ModRM/SIB addressing. MOV may store a register
or an immediate. Integer ADD, OR, AND, SUB, XOR, CMP, TEST, INC and DEC
accept 32/64-bit memory operands. A modifying operand checks the entire span
for read and write once; comparisons and tests only require a read. MOVZX
zero-extends a byte or word to a 32/64-bit register; byte CMP and TEST read
only their byte operands, including AH..BH when there is no REX prefix. NEG
and NOT support 8/16/32/64-bit registers and memory. A byte/word register
write preserves all other bits. NEG sets arithmetic flags as zero minus its
operand; NOT leaves flags unchanged. Direct CALL pushes the
real return address on the guest stack; PUSH/POP of 64-bit registers and
signed-immediate PUSH use the same memory. RET (including its optional
unsigned 16-bit stack adjustment) reads the real stack word, not a shadow
stack. Its targets are the mapped continuations of discovered direct CALLs.
A legal x86 target outside that set is not yet supported. An unreadable stack
word or unknown target traps before RSP advances.

A register JMP can follow a target computed by a fixed-address LEA or
immediate MOV, including register copies and intervening independent work.
If control can enter after the definition, the actual 64-bit register must
match. A load, an unknown arithmetic value, or a different target is not
silently redirected. This is not general indirect control flow.

STOS stores AL/AX/EAX/RAX; CLD and STD select its direction. The separate
32-bit address-size override (EDI/ECX) is unsupported. For REP STOS,
RCX is a 64-bit element count: zero does not even probe RDI. Each completed
element must fit a writable region. A fault preserves the completed prefix,
including RCX and RDI, and never writes half the failing element. For this
synchronous, unshared process, Wasm checks each contiguous span once, then
fills equal bytes in bulk or writes each whole word. Shared memory and
interrupt delivery inside a span are outside this process profile.

A fresh process starts with
a 16-byte-aligned stack, `argc`, `argv`, `envp` and a terminated auxiliary
vector, following the [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex).
It provides page size and entry address; if the ELF maps its program headers,
it also provides PHDR, PHENT and PHNUM. One readable segment or the stack
can be written to fd 1/2. Admitting a static PIE is not the same as running
every instruction or system call in it. The [arch_prctl](https://man7.org/linux/man-pages/man2/arch_prctl.2.html)
process service supports SET_FS and GET_FS only. Each fresh process starts
with base zero. SET accepts even an unmapped base below the four-level Linux
`TASK_SIZE_MAX` (2^47−4096); GET needs a writable eight-byte destination.
FS adds that base to explicit memory operands in 64-bit arithmetic; LEA
does not add it. This is not PT_TLS loading, GS, or thread creation.
File opens, external dynamic linking, general indirect
branches and kernel boot are not implemented. This is not all of Linux.
An executable outside the profile can be rejected during translation or trap
at an unsupported instruction. The limits are explicit in `src/translate.h`.

`open(translatorBytes)` returns an ELF-to-Wasm translator. Its PIE placement
is reproducible, not randomized; `translate(elf, {loadBias: 0x100400000n})`
checks an alternative aligned user address. A fixed `ET_EXEC` is not rebased.
Pass the generated
bytes to `run(bytes, write, { argv, env })`; for repeated invocations compile
once with `WebAssembly.compile(bytes)` and pass that module to `run`. The
code is shared, not the process instance or its writable memory. Inputs
are NUL-free text or Unix byte strings (at most 256 entries and 64 KiB with
terminators). The defaults are `argv: ["sods"], env: []`.
Use the translator and adapter from the same build; old module formats are
not reinterpreted. The stack is 256 KiB and the input-length table is 1 KiB.
The synchronous `write(fd, bytes)` transport returns the number of bytes
delivered or a negative I/O error. No browser or Node-specific API defines CPU
behavior.

There is no legacy engine, host-native escape hatch, second interpreter, or
special case for a particular kernel. BIOS, a general PC chipset, and universal
ELF compatibility are not claims of this package. Unsupported inputs fail
explicitly. A kernel banner alone is not a boot result.
