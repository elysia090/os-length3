# Static-process contract

Full-machine physical RAM and page walking have a [separate entry point](machine/README.md); they are not the ELF process memory map.

Start with the ELF mapping and the instructions the running process actually
needs. An unsupported image is rejected at admission. An unsupported reached
instruction or edge traps; an untaken faulting branch does not. This is not a
full Linux ABI, a general x86 CPU, or a kernel boot witness.

## Read the code in execution order

1. [index.mjs](index.mjs) copies guest bytes into a freestanding Wasm translator.
   [elf.c](elf.c) admits the image, load ranges, permissions and initial PC.
2. [x86.c](x86.c) decodes instructions. [translate.c](translate.c) discovers
   reachable starts, records direct edges and forms blocks. [starts.c](starts.c)
   indexes PCs; [targets.c](targets.c) checks register-jump definitions.
   The initial unit decodes at most 4,096 distinct starts; a remaining direct
   successor is a verified address, not yet an instruction. Edges inside the
   compiled unit stay direct. A taken edge outside it requests its original
   guest PC. A known root CALL continuation may retire one pop before that
   request; arbitrary return addresses never acquire that right. The linked
   `Image` resumes, but its raw root Wasm alone cannot translate the remainder.
   A cold straight line has the same bounded length. This design budget is one
   eighth of the 32,768-start image cap, not a proven optimum or time bound.
   It keeps the existing 2,529-start single-root conformance case intact.
3. [module.c](module.c) assembles the Wasm module; [wasm.h](wasm.h) writes Wasm
   instructions. [address.c](address.c) maps instruction operands to checked
   spans. [integer.c](integer.c) handles arithmetic/flags, [xmm.c](xmm.c)
   handles XMM data and bitwise operations, [calls.c](calls.c) stack control, and
   [string-memory.c](string-memory.c) string memory operations.
4. [process.c](process.c) constructs the initial stack and checks process memory.
   [syscall.c](syscall.c) emits one process service shared by its syscall sites;
   [heap.c](heap.c) maintains the private program break; [mapping.c](mapping.c) admits a fixed guard inside it.
   [fragment.c](fragment.c) emits selected new code; [image.mjs](image.mjs)
   connects Wasm functions and their original process state, not x86 semantics.

## Image and process entry

- Immutable AMD64 `ET_EXEC` uses its linker addresses. Static PIE requires an
  in-image dynamic table identifying a PIE and no external interpreter,
  needed libraries or `PT_TLS` segment. The loader applies a bias to the
  mappings, entry and PHDR values. It never walks or applies guest relocations:
  the original startup code operates on its own data.
- `translate(elf, {loadBias: 0x100400000n})` selects an alternative aligned
  user-space base for PIE. The default placement is deterministic, not ASLR.
  Use the translator and adapter from the same build. Hard limits, including
  image span and distinct decoded starts, are in [translate.h](translate.h).
  [Source admission](source.c) takes an ordinary, attached, non-shared
  `Uint8Array` (up to 32-bit file offsets). Wasm reads the ELF header and each
  program header once; it requests only the **union** of their file ranges and
  nonempty PT_LOAD inputs. The adapter transports each selected byte once, holds
  no caller view after admission and never hashes the file. Section data, holes
  and trailers outside that union are not read. Extended PHDR counts are not
  admitted. Program-header staging reuses the unused output buffer and expires
  before emission. Only compact load bytes need backing, grown in 64 KiB pages,
  independently of file length. The caller's mutable input can be changed
  or detached immediately after `translate(elf)` returns an image. The emitted process has
  separate per-mapping file bytes and zero-filled BSS even for aliased file
  intervals. Cold translation retains the owned source until the image is no
  longer used; a static translator may reuse its pages, without clearing or
  promising to return them to the engine. `image.source` counts caller bytes,
  internally restaged header bytes, decoded program headers, file unions,
  per-mapping file/zero bytes and the page-rounded source high-water
  reservation, not wall time.
- Entry gets a 16-byte-aligned stack with `argc`, `argv`, `envp`, `AT_PAGESZ`,
  `AT_ENTRY`, `AT_UID/EUID/GID/EGID`, `AT_RANDOM` and a terminated auxiliary vector. `AT_PHDR`, `AT_PHENT` and
  `AT_PHNUM` are included if the image maps its headers. See the [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex).
- The guest stack is 256 KiB. Its adapter accepts NUL-free text or Unix byte
  strings: up to 256 entries and 64 KiB including terminators, with a 1 KiB
  input-length table. Defaults: `argv: ["sods"], env: []`.
- At launch, Web Crypto supplies 16 fresh bytes to the instance, once. Guest
  `AT_RANDOM` points to those bytes on its stack (as in [Linux ELF startup](https://github.com/torvalds/linux/blob/master/fs/binfmt_elf.c)).
  Translation does not read entropy. For an explicit replay, pass a 16-byte
  `Uint8Array` as `randomBytes`; ordinary execution never falls back to a fixed seed.

## Instructions and memory

| Group | Scope |
| --- | --- |
| Integer/data | 8/16/32/64-bit integer MOV between registers or memory, including opcode-embedded and ModRM immediates; 32/64-bit LEA, CWDE/CDQE and MOVSXD, MOVZX from byte/word, MOVSX from a byte to 16/32/64 bits or a word to 32/64 bits, and alignment NOPs. |
| Arithmetic/flags | ADD, OR, AND, SUB, XOR, CMP, TEST, INC/DEC and NEG/NOT support their register/memory forms at 8, 16, 32 and 64 bits, including AH..BH without REX. Group-1 imm8 sign-extends for opcode 83; tests and compares do not write their operands. Byte/word writes preserve the rest of the GPR. NEG sets flags as zero minus the operand; NOT preserves flags. |
| XMM data | Legacy MOVD/MOVQ to/from GPR or memory, MOVQ between XMM/m64, MOVLPS/LPD and MOVHPS/HPD to/from unaligned m64 (untouched half preserved), register MOVHLPS/LHPS and PUNPCKLQDQ, register XORPS/XORPD/PXOR (no memory forms for these XORs), unaligned 16-byte MOVUPS/MOVUPD/MOVDQU, and 16-byte aligned MOVAPS/MOVAPD/MOVDQA. Aligned memory moves check the guest linear address after FS addition and the entire span before either lane commits. Faults are exposed as Wasm traps, not guest signal subcodes. No floating-point arithmetic, VEX/AVX or MMX. |
| Set byte | SETcc writes 0 or 1 to r/m8 for the same sixteen conditions as Jcc; no flags change. A memory destination needs write but not read permission even when the predicate is false. AH–BH are available only without REX; ModRM.reg is unused. |
| Unsigned division | DIV r/m8/16/32/64 reads its divisor before testing zero or an unrepresentable quotient. AX holds AL/AH for byte results; wider forms set the accumulator and data registers. No result is committed on failure. A zero high half uses one ordinary Wasm divide. Otherwise 128/64 uses two normalized base-2³² quotient digits with at most two corrections each, not a loop per bit. The six arithmetic flags are undefined on success. Signed IDIV is not in this profile. |
| Conditional move | All 16 CMOV conditions use the same predicates as Jcc. The 16/32/64-bit source is read even if the move is not taken; a bad memory source faults before updating the destination. A dword result clears the upper half on either outcome. No flags change. |
| Register exchange | XCHG swaps two old register values, including byte lanes in the same GPR. A dword register write clears its high half; short opcode 90 without REX.B is NOP. The implicitly locked memory forms are not implemented. |
| Compare and exchange | CMPXCHG with a memory destination, with or without LOCK, on ordinary process-private RAM. Both outcomes require one full readable and writable operand. Success stores the source and preserves RAX; failure leaves the bytes unchanged and writes the old destination to the accumulator. Comparison flags come from accumulator minus old destination. No shared memory, inter-thread locking, register destination, CMPXCHG8B or CMPXCHG16B. |
| Shifts | SHL/SAL, SHR and SAR on 8/16/32/64-bit registers or one read/write memory span, with immediate count, implicit one, or CL. Constant counts specialize at translation. A CL count is masked once and branches only on zero; only defined flag bits are promised. Count zero preserves flags but still checks memory access and zero-extends a dword register destination, as observed on Intel i7-10510U. No rotate or group /6 alias. |
| Register bit test | BT selects one bit of a 16-, 32-, or 64-bit GPR: the register or imm8 index is modulo that width. CF receives the bit, ZF is unchanged, both operands remain intact; OF, SF, AF and PF have no defined result. No memory bit strings, LOCK, or modifying BTS/BTR/BTC forms. |
| Carry arithmetic | ADC and SBB consume the old CF at 8/16/32/64 bits and update CF/PF/AF/ZF/SF/OF from the original operands and truncated result. Register, memory and immediate forms are admitted. LOCK on a memory destination follows the private-memory rule below. |
| Signed multiply | IMUL r,r/m (0F AF) and immediate IMUL (69/6B) multiply signed 16-, 32- or 64-bit operands into a register. [multiply.c](multiply.c) computes CF/OF from an exact signed upper half or a translation-time bound; SF/ZF/AF/PF are undefined. Single-operand MUL/IMUL instead retire both halves of the full unsigned/signed product; CF/OF indicate whether the low half alone represents it. |
| Direct control | All 16 conditions with short/near branches. Direct CALL pushes the real return PC to guest memory. The exact four-byte ENDBR64 landing instruction is a no-op here: this process profile does not enable CET indirect-branch tracking. PUSH takes a 64-bit register, signed immediate or memory word; POP a 64-bit register or memory word. RET and RET imm16 read the real guest stack; no shadow stack. |
| String memory | [MOVS and STOS](string-memory.c) copy or store one byte/word/dword/qword. Bare MOVS snapshots readable [FS:]RSI, writes RDI, then advances both 64-bit indices according to DF; flags and RCX are unchanged. STOS stores the accumulator and advances RDI. F3 REP retires only whole elements and leaves both memory and flags untouched for count zero. [REP MOVS](repeat-move.c) checks one source and one destination span per chunk; safe overlap is one bulk copy, destructive overlap propagates already-written bytes, and sub-element overlap snapshots one element at a time. Address-size overrides and F2 MOVS are outside this profile. |

For these lane moves, each referenced XMM costs two per-instance i64 globals;
an unused register costs none. MOVD/Q into XMM zeroes the remaining bits of
its 128-bit destination. A full transfer validates the entire 16-byte span
before either lane is committed. These operations do not need Wasm SIMD or
host floating-point support. See the [Intel instruction reference](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html).

Modifying arithmetic checks one entire span for read **and** write; CMP/TEST
require only read. [LOCK](https://cdrdv2-public.intel.com/774492/325383-sdm-vol-2abcd.pdf#page=719)
on a memory destination is admitted for ADD/ADC, SUB/SBB, AND/OR/XOR,
INC/DEC, NEG/NOT, and the documented CMPXCHG. A private, synchronous
instruction has no suspension or sibling guest between its load and store.
This is not a shared-memory atomic, split-lock diagnostic, or host fence;
other lockable x86 instructions are not silently emulated.
For REP STOS, zero count does not even probe RDI. Every
completed element fits one writable region. A fault preserves completed bytes,
RCX and RDI; it never writes half the failing element. In this synchronous,
unshared profile one check covers a contiguous span. Identical bytes can be
filled in bulk. Shared memory and intra-span interrupts are outside the profile.

RET may target the mapped continuations of discovered direct CALLs. An
unreadable return word or unknown destination traps before advancing RSP.
Register JMP can follow a fixed-address LEA or immediate MOV, including
register copies and intervening independent work. If control can skip the
definition, the actual register must match the candidate. A load, unknown
computed value or different runtime destination is not silently redirected.
These limits are not general indirect control flow.

A memory PUSH reads the explicit 8-byte operand before writing `old RSP - 8`.
A memory POP reads 8 bytes at the old RSP before writing its explicit operand;
only a destination based on RSP uses the incremented value. An FS override
applies to the explicit operand, never the implicit stack. Both take a full
snapshot before an overlapping store; a fault leaves RSP and FLAGS unchanged.
The usual single-mapping rule applies to each word. This adds the memory forms
`FF /6` and `8F /0`, not 16-bit or address-size-overridden stack operations.

Near indirect CALL (FF /2) reads a 64-bit register or memory target. For
an already translated block entry, dispatch is entirely in the generated
Wasm. The model follows the tested Intel x86-64 machine: read the operand,
write the eight-byte return slot, check target canonicality, commit RSP,
then fetch. An unreadable operand leaves the slot untouched. A noncanonical
target leaves the return word written but RSP unchanged; a failed fetch
leaves RSP decremented. These are observations on an Intel i7-10510U,
not a claim about every CPU. A return-slot store must fit one writable
guest mapping: an incomplete slot writes nothing, and two adjacent
writable PT_LOADs are not combined, unlike native Linux.

Near `JMP r/m64` takes no stack action. The memory form (`FF /4`) reads one
complete eight-byte target from a readable mapping, checks its full guest
address, and hands it to the same executable-entry resolver as CALL. A cold
target resumes without replaying the jump; no return continuation is created.
The initial register form retains the statically proven-edge rules above.

## Physical wall-clock input

For raw `clock_gettime(228)`, this user-mode profile implements `CLOCK_REALTIME`
(ID 0, Linux int width). One physical sample supplies signed UTC milliseconds;
Wasm computes `tv_sec` and `0 <= tv_nsec < 1000000000`, including pre-epoch
times, and writes the 16-byte guest timespec. Normal `run` samples the actual
wall clock at each request. It can jump; it is **not** a monotonic timer or a
nanosecond-precision source. Replays can pass a synchronous
`realtimeMilliseconds()` provider returning a safe integer. No host clock ID,
guest pointer, or guest bytes cross this input port. A raw Wasm instance
without a bound clock traps **only if it requests the clock**; no synthetic
timestamp, kernel, vDSO or other clock ID is substituted. A single permitted
mapping needs one destination lookup. At a permission seam this profile
copies the writable prefix then returns EFAULT, matching the observed Linux
x86-64 boundary behavior rather than promising universal kernel copy granularity.

## Private program break

Raw Linux x86-64 syscall 12 returns the requested address on success and the
old break on refusal, not the libc wrapper's status. This profile starts at
the next 4 KiB boundary at or above the image end; Linux may choose a different
base under ASLR. At most 16 MiB may grow, never through the stack or the end of
user space. One heap is private to one process, readable/writable and never
executable. There is no overcommit or shared address-space contract.

A private anonymous mmap with zero offset has two admitted forms. A fixed,
in-heap PROT_NONE guard can coalesce with its neighbor; a disjoint second guard
or replacement outside the heap is refused. Shrink clips the guard. A null
hint with PROT_READ|PROT_WRITE appends fresh 4 KiB pages in a disjoint, private
16 MiB window. Zero length is EINVAL; no space or backing is ENOMEM. Other
hints/protections, file-backed/shared mappings, and mprotect are not provided.
Anonymous munmap is bounded to this immutable-ownership arena: aligned
intervals can revoke interior pages; a released suffix becomes reusable.
Revealed pages are zeroed before use. Two levels of hole bits bound the next
present-span search for normal access, REP and I/O without scanning prior mappings.
The two RW arenas are never executable. Each lookup visits the fixed ELF/arena
tree, not a list of prior allocations.

The break is byte-exact; a same-page shrink preserves bytes, removed whole
pages cannot be read and reappear zero. Neither arena reserves Wasm RAM at
launch. The first 4 KiB uses one 64 KiB physical page. Existing capacity
costs no copy or grow; a tail extent extends in place. Only a blocked extent
moves, copying its mapped prefix to a new allocation sized at least twice its
old capacity or the requested size, capped at 16 MiB. An engine refusal
changes neither arena. Wasm cannot shrink: before the cap the sum of abandoned
extents is a geometric sum below the latest capacity; counting a last clipped
growth it stays below twice the final capacity per nonempty arena. Cumulative
copied bytes satisfy the same bound; live plus abandoned capacity is below
three times the sum of both final capacities, excluding the initial image and
stack. See [Linux brk(2)](https://man7.org/linux/man-pages/man2/brk.2.html).

## Runtime-selected code

Pass the image returned by `translate(elf)` to `run`. It owns a snapshot of
the ELF and its chosen load bias and profile. At an executable indirect target
outside the initial block graph, Wasm returns the exact PC. The image's Wasm
compiler decodes previously unseen instruction starts and emits a straight-line
fragment. JS compiles that Wasm, connects it once to the requesting process,
and enters the requested body, without repeating the preceding CALL or RET.
Later calls use the Wasm PC index and the process's own function table. A
RET must select a static continuation or one whose originating CALL fragment
was linked in this process. A different process's discovery does not grant
permission; this restriction is narrower than general x86 RET. There
is no host instruction loop or shared mutable guest RAM, call stack, or XMM state.

The work counters distinguish suspensions, new decoded/emitted instructions,
translation units, successful fragment compilations and process-local links.
The index uses up to two binding slots per distinct start (65,535 slots
maximum); the translation workspace retains a 16-bit ordered list of at most
32,768 starts. Caches belong to one image; reusing that image avoids copying
or parsing the ELF again. There is no eviction in this bounded profile.
Entering an old straight-line interior may emit a suffix from existing IR; this
is not a claim that all distinct overlapping entries have linear total output.
The initial root's `image.bytes` is an independent copy. You can run those
bytes or a previously compiled root module without an image; a required new
entry then raises `RangeError` with the full `guestPC`, not a successful exit.
This contract covers immutable executable mappings, not self-modifying code.

### Additional user instructions

Immediate register SHLD/SHRD obey the 5/6-bit count mask, leave defined
flags unchanged for zero, and admit only defined 16-bit counts. BSF/BSR scan
16-, 32- or 64-bit registers/memory and set ZF on zero; do not rely on the
undefined destination then. These are not BMI feature advertisements.
The register-only SSE lane operations include PSHUFD/SHUFPS, packed dword
shifts, OR, and high/low integer unpack. All use the same sparse XMM storage
and cold linkage as other XMM operations. Their memory forms are not admitted.

## Process services and limits

- **Immutable namespace (standalone only).** Pass `{files:[{path,bytes}, …]}` at ELF admission.
  Declare parents before children. A directory has neither bytes nor size; a
  regular file with `size` only can be statted but not opened. A directory with
  `complete:true` certifies that all of its children were supplied: only then
  does an absent name return ENOENT. Unknown paths in partial directories trap.
  The immutable root includes `/dev/tty`; no host paths or file descriptors are opened.
  Wasm resolves names (including `.`, `..` and repeated slashes), checks traverse
  permission and supplies the guest's actual metadata for stat/access. Open read-only
  files support read, seek, independent offsets per open and shared offsets after dup.
  Offset, descriptor ownership and close-on-exec are local to each process.
  The bounded grant accepts up to 13 additional canonical entries, 256 name
  bytes in total (including built-ins) and 16 KiB file content. Files with no
  supplied content cannot manufacture bytes. `profile:"userspace"` rejects
  standalone grants: pathname and descriptor ownership then belongs to its OS.
- [Guest descriptors](descriptors.c) initially bind 0 to a read-only input stream
  and 1/2 to write-only stdout/stderr. The three stream descriptions have
  immutable access modes; `F_GETFL` reads that mode, not a host descriptor.
  Each process has 64 slots, with per-slot close-on-exec bits. It supports
  `F_GETFD/SETFD`, `F_DUPFD[_CLOEXEC]`, `dup2` and `close`. Allocation uses
  one free-bitmap selection, without a slot scan. Replacing a slot does not
  change its saved aliases. No stdin transport, exec, `F_SETFL`,
  or other fcntl operations are simulated. These streams are not terminals:
  `ioctl(TIOCGWINSZ)` and `ioctl(TIOCGPGRP)` return `-ENOTTY` on an open descriptor without touching
  its output pointer; closed descriptors return `-EBADF`. Other controls are
  unsupported, not a blanket `-ENOTTY`.
- The guest session **has no controlling terminal**. This is independent of
  whether 0, 1 or 2 have been closed or duplicated. Raw `open("/dev/tty",…)`
  returns `-ENXIO` without allocating an fd. An unadmitted flag is not silently accepted. In particular, a full table rejects
  an in-profile open with `-EMFILE` before reading the pathname. [Linux controlling terminal](https://man7.org/linux/man-pages/man4/tty.4.html).
- `write` accepts a single readable guest mapping (including the stack).
  The callback receives the bound output channel (1 or 2), not the guest's
  temporary descriptor. It borrows bytes synchronously; copy them to retain them.
  Return an integer in signed-i32 range: a negative error, or an accepted
  count no larger than the offer. Nonintegers, promises and overflow are
  rejected before Wasm conversion; a thrown callback error propagates.
  [`writev`](vector-write.c) imports at most 1024 x86-64 records, checking
  signed lengths, four-level user addresses, and the 0x7ffff000 transfer cap.
  Descriptors are snapshotted once. The synchronous, drained pipe model offers
  up to 4096 bytes at once: by reference when one record and one readable
  mapping cover the entire offer; otherwise through a private page-sized buffer. A data fault does not publish a
  partial piece; earlier completed pieces still count. A short or negative
  transport result ends the call. This does not emulate kernel pipe capacity,
  scheduling, or competition between writers. [Linux vector import](https://github.com/torvalds/linux/blob/v6.12/lib/iov_iter.c).
  `exit` and `exit_group` end this one process and return its status.
- [arch_prctl](https://man7.org/linux/man-pages/man2/arch_prctl.2.html) supports
  SET_FS/GET_FS. Fresh FS base is zero; SET accepts even an unmapped base below
  the four-level Linux `TASK_SIZE_MAX` (2^47−4096); GET requires a writable
  eight-byte destination. FS adds its base to explicit memory operands using
  64-bit arithmetic, not to LEA. This is not PT_TLS loading, GS or threads.
- This kernel-less profile has one fixed, nonroot numeric principal: all real,
  effective and saved UIDs/GIDs are **65534**, independent of the host. The
  four entry auxiliary values and scalar ID queries name that same principal.
  `getresuid/getresgid` write real, effective, then saved, in 4-byte units;
  `-EFAULT` leaves earlier whole words but none of the faulting word. This
  does not grant privileges, change IDs, or implement credential mutation.
- Each process is init and the sole task in its own PID namespace: PID = TID = 1,
  and `getppid` returns 0 because the parent is not visible in this namespace.
  `set_tid_address` registers a 64-bit address without accessing it and
  returns the same value as `gettid` and `getpid`. The only `prctl` option is
  `PR_GET_TID_ADDRESS`, which copies the current registration to guest memory.
  [Linux](https://github.com/torvalds/linux/blob/master/kernel/fork.c) clears
  the pointed-to word and wakes a futex only with another user of the same
  address space. Here exit discards the registration, not its pointee.
  Shared address spaces, thread creation and futex services are unsupported.
- The one private task is its own group and session leader (ID 1). It can query
  its group/session and finite process/descriptor limits (1 and 64). No guest
  task or limit is borrowed from the host. Spawning, arbitrary resource limits,
  changes to limits, a controlling terminal, and job control are not implemented.
- Each kernel-less guest initially owns its own root as its working directory.
  No path mutation or host directory is mounted in this profile. Raw Linux
  [`getcwd`](https://github.com/torvalds/linux/blob/v6.12/fs/d_path.c) returns
  the two bytes `/\0` and the count 2. A 64-bit size below 2 returns ERANGE
  before any user access; an unwritable output returns EFAULT, retaining only
  a writable prefix. This is not `chdir` or a general VFS.
- Raw x86-64 `uname` writes the [six 65-byte fields](https://github.com/torvalds/linux/blob/v6.12/include/uapi/linux/utsname.h)
  of [this process profile](uts.c): `Sods`, `sods`, `user-mode`, `unversioned`,
  `x86_64`, and an empty domain. Each field is NUL-terminated with zero padding.
  This is not a booted Linux kernel or the host's hostname/version. There is
  no hostname mutation or personality emulation. All 390 bytes in a single writable mapping take one permission
  lookup and one bulk copy. At a mapping edge a bounded binary search finds
  the writable prefix; the first inaccessible byte returns EFAULT. Full-system Linux would supply its own identity.
- Raw [rt_sigprocmask](https://man7.org/linux/man-pages/man2/sigprocmask.2.html)
  owns one initially empty 64-bit blocked set per guest task. BLOCK, UNBLOCK
  and SETMASK ignore SIGKILL/SIGSTOP. A non-null input is read before any
  update; an invalid output can return EFAULT **after** the mask has changed.
  A single guest span uses one checked word. At an edge, this profile copies
  successive permitted bytes up to the first fault, matching the checked
  x86-64 Linux fixture; partial-copy length is not a portable Linux promise.
  No host mask, asynchronous signal delivery, handler invocation, or pending queues.
- Raw x86-64 [rt_sigaction](https://github.com/torvalds/linux/blob/master/kernel/signal.c)
  stores and retrieves the 32-byte handler/flags/restorer/mask for guest signals
  1–64. Every fresh slot starts at default; SIGKILL/SIGSTOP can be queried but
  not changed. Registration keeps only the x86 UAPI flags (`0xdc000807`) and
  removes those two signals from the action mask. Handler and restorer are
  opaque guest values, never executed during registration. This does **not**
  implement delivery, child events, signal frames, or return from a handler.
  [usercopy.c](usercopy.c) checks each input before committing, and enforces
  the same prefix-on-fault rule on output as for the blocked mask.
- Ungranted filesystem access, shared libraries, a general chipset, BIOS and kernel execution
  are not implemented. See [acceptance fixtures](../test/README.md) for the
  separate boundaries between a process demonstration and a full system.

### Optional bounded Worker output

The usual synchronous `run(image, write, options)` needs no shared memory.
For a Worker that blocks on the physical write, import `writeTicket` from
`sods/write-ticket`: create one ticket per offer, send its 8-byte shared
buffer to the host, then `wait()` on the Worker. The host reconstructs it with
`writeTicket(buffer)`; the first `reply(signedI32)` or `cancel()` wins, all
later settlements return false. Cancellation throws AbortError from the wait;
it neither reports a guest errno nor pretends the whole Worker has exited.
On stop, cancel the held offer, await the real run unwinding, and retire/join
the owning Worker before reuse. A failed cancellation does not stop execution:
the prior reply already won or cancellation already won. Observe real run
retirement, or cancel a subsequent outstanding offer. Do not recycle a ticket
or use an old reply
for another offer. The embedder owns Worker lifetime. This optional adapter
requires shared memory/Atomics (cross-origin isolation in a browser).
