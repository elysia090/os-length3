# The first checked protected-mode kernel interval

This is the pinned Debian Installer 13.8 amd64 direct boot, not an ELF user
process, installed Debian system, or Prompt Worker. The checked interval
loads the GDT register and flat data descriptors, establishes the next
stack, takes the same-privilege far return, and installs the first IDTR.
The checked path performs the opening PUSHFD/POPFD of CPU verification
and stops before its first CPUID with no bound manifest. It has not
entered long mode, initialized Linux, or reached userspace.

The source path follows the same compiler, verifier, and execution core:

1. `verifieder/boot/` admits the immutable bzImage, initrd, and command line
   to six nonoverlapping physical RAM ranges and checks the protected
   handoff. It constructs the setup header, E820, GDT, and five byte sources
   without allocating a flat 512 MiB buffer.
2. `compiler/x86/protected.rs` supplies initial protected-profile operands.
   CLD/CLI clear independently represented flag bits; privilege is checked
   for CLI. LEA uses the ordinary ModR/M/SIB decoder and the same affine
   address row, with a protected32 absolute-displacement and no REX context.
   Near CALL and register/immediate PUSH share one exact 32-bit stack
   write contract. Register POP uses the checked read contract; when its
   destination is ESP, the loaded word wins. The same four-byte
   SS contract can sample the 32-bit EFLAGS image or replace its
   writable fields. Near/far RET have a typed stack frame and no static
   successor. The checked carrier projects the
   stack address and ESP after the authorized frame before exposing either.
   Ordinary 32-bit data loads/stores use the same sample lanes on
   this flat segment profile. A typed ADD/SUB status snapshot retains the
   latest arithmetic inputs until the owner publishes the final flags.
   Memory observations do not overwrite the saved quiet prefix before
   successful physical authorization. The protected32 decode also admits
   CPL0 LGDT/LIDT as a typed six-byte (limit16/base32) read, not as a GPR
   load. Its publication changes only the selected table register; it
   does not read the referenced table or reload a hidden segment cache.
   A bare register-source MOV to DS/ES/FS/GS/SS samples the low 16 bits
   from the identical checked carrier. It leaves all GPRs/flags unchanged.
   Decode yields ordinary register transfers or homogeneous projections of
   the exact inputs to a typed observation. A projected address or value
   is not yet an authorized read or write. All eight register values
   project to low 32 bits at architectural cuts.
   The initial unpaged owner does not admit interrupt-enabled, tracing, or
   virtual mode, or guess at instructions split across pages. The later
   compatibility instruction-fetch slice is a separate profile of this
   same owner and does not reuse physical addresses for data effects.
3. `execution/protected/` fetches the funded prefix from the current owner,
   within one physical page. It selects a common basis for the normalized
   rows by intersecting their existing Affine/BitLinear admissibility. It
   closes the maximal covered prefix at a basis conflict before binding
   the next instruction, not at an opcode count or a guest fallback.
   Only one common compiler, Verifieder and Wasm-body evaluator is bound
   and run. The owner publishes registers, flags and their undefined
   mask, the exact decoded-byte EIP and retirements only after a checked cut.
   In the 32-bit logical family AF is undefined. Its stored zero is a
   canonical representative, not a claim of a hardware zero. An
   arithmetic status write or a committed POPFD defines it again. A basis conflict means no
   single pointwise basis in these two representations, not sequential
   necessity or an unfenced memory operation.
   A funded CALL first checks the complete 4-byte SS-relative store; then the
   return word, stack pointer and control target become visible together.
   PUSHFD stores the pre-instruction flags image with RF and VM cleared.
   POPFD changes only its allowed CPL0 fields after the complete frame
   read. Reserved, VM, VIF and VIP bits are preserved; RF is cleared.
   ESP and the new flags/mask publish together. A result enabling an
   unmodeled interrupt/debug/task state or changing the undeclared CPU
   identification capability ends before that commit.
   It does not fetch the target inside the same memory/control frontier.
   An ordinary data read or write also ends the checked interval. Failed
   authorization consumes only the attempted effect and publishes prior
   completed operations, never a partial load/store or register change.
   `verifieder/boot/segments.rs` separately checks a non-null RPL0 GDT slot
   against the inclusive byte limit, validates the full eight bytes as a
   present, ring0, flat, 32-bit writable data descriptor, and derives any
   accessed-bit change. The owner checks the full physical interval, sets
   just A when clear, and then publishes only the selected cache. Far RET
   first checks the two complete SS words. It uses the same GDT contract
   with a present, ring0, flat, nonconforming 32-bit code descriptor and
   updates CS, ESP and EIP together. It ignores the high half of the selector
   word and does not fetch the target in that cut. Near RET reads one SS
   word and does not reload CS. An admitted MOV SS sets the internal
   interruptibility shadow. A zero-budget or
   unresolved attempt does not consume it; the next actual retirement does.
   Consecutive MOV SS without an intervening retirement, external event
   delivery, LDT, privilege-changing or immediate-pop returns, nonzero CPL,
   null loads, non-flat descriptors, and guest exception delivery stay out
   of scope. No old machine, guest replay,
   CPUID fabrication, or fallback path is linked.

The exact stock entrance is EIP `0x01000000`, ESI `0x9000`,
ESP `0x40000`, CS/DS `0x10/0x18`, CR0 `0x11`, and EFLAGS `0x2`.
A 0 grant makes no publication. Split grants retire CLD, CLI and
LEA ESP,[ESI+0x1e8] at end PCs `0x01000001`, `0x01000002` and
`0x01000008`. The next grant to CALL writes `0d 00 00 01` at ESP
`0x91e4` and retires to EIP `0x0100000d` with EFLAGS `0x2`.
A full 8192 grant retires the same four in one checked transfer. The
next grant reads that return word through POP EBP, then publishes
ESP `0x91e8`, EBP `0x0100000d`, and EIP `0x0100000e`. One more grant
covers SUB, LEA and the ordinary MOV store in one checked transfer:
EBP is `0x01000000`, EAX is `0x01b95010`, EFLAGS is `0x6`, and
the four bytes at `0x01b95012` are `10 50 b9 01`. All eight exact
single-instruction grants and the first three grouped cuts produce the
same state there. At `0x0100001a`, one more checked transfer reads
`2f 00 10 50 b9 01` and publishes GDTR base `0x01b95010`, limit
`0x2f`, with no cached segment change. The next grant admits
`MOV EAX, 0x18` and the first segment load. The data descriptor at
`0x01b95028` changes from `ff ff 00 00 00 92 cf 00` to
`ff ff 00 00 00 93 cf 00`, exactly one byte, as DS is published.
ES/FS/GS/SS then load from the same GDT slot without a second write.
At EIP `0x0100002c` the MOV SS has retired and the shadow is live.
The following LEA publishes ESP `0x01b9b000` at EIP
`0x01000032` and clears the shadow. The two PUSH instructions place
`3c 00 00 01 08 00 00 00` on the checked stack at `0x01b9aff8`.
At total retirement 20, the far return uses exactly that frame and
the eight bytes of GDT slot `0x08`, sets only its accessed bit
(`9a → 9b`), and publishes CS `0x08`, EIP `0x0100003c`, ESP
`0x01b9b000` at one cut. The same owner follows real calls and stack
operations into the early IDT helper. Its first AND/OR/store uses one
BitLinear cut, including the simple register address. The next logical
pattern closes before the store at `[ECX+4]`, which needs an Affine
address row to propagate carry. This creates no state or memory change
for the store until its own funded transfer.

The two writes produce the 8-byte IDT gate
`c0 ed 08 00 00 8e b7 01` at `0x01b95368`. At retirement 43,
LIDT reads `ff 00 80 52 b9 01` from `0x01b95380`, publishes
IDTR base `0x01b95280`, limit `0xff`, and changes no GDT cache.
This checks the bytes and table register, not delivery of an interrupt.
In CPU verification, PUSHFD stores the EFLAGS representative
`06 00 00 00` at `0x01b9aff8`; its source still has the
undefined AF mask `0x10`. PUSH 0 stores exactly four zeros
at `0x01b9aff4`. POPFD reads that word and publishes ESP
`0x01b9aff8`, EFLAGS `0x2` and undefined mask `0`.
MOV EAX,0 retires to `0x01b5ef09` as the 51st instruction.
The next exact bytes are `0f a2` (CPUID). The default returns the
scope stop `CpuId(NoManifest)`; it does not issue CPU register results.
The qualification compares
all 51 single-instruction cuts against 33 grouped cuts with the same
stack bytes, GDT, IDT gate, flags and registers. The read/write
counters are committed observation bytes, not measurements of all
fetch or checking work. No subsequent instruction is attempted via
a different evaluator.

## Platform evidence at the CPUID boundary

The read-only `ProtectedOwner::capability_evidence` audit starts from the
installed protected owner, not the host or a claimed bitmask. It does not
execute CPUID, choose a vendor string, or produce leaf results. The pinned
verifier demands CPUID.1.EDX mask `0x07008161` at `0x01b5ef89`
and CPUID.80000001h.EDX bit `0x20000000` at `0x01b5efac`.
They identify mandatory checks at this kernel boundary, not all later
Linux requirements or supported capabilities.

There is one opt-in diagnostic profile, `IdentityOnlyV1`, selected on
the verified boot plan before attachment. It is not a boot-capable CPU
or the default launch. Its bare CPL0 Protected32 CPUID leaf 0 returns
maximum basic leaf 0 and the fixed project identifier `SodsVirtual1`
in EBX:EDX:ECX byte order. The guest input ECX cannot change it. No
caller can supply a bitmask or vendor payload, and nothing consults the
host CPU. Other leaves stop out of scope; the profile does not claim
Intel/AMD unspecified-leaf behavior, ID-bit mutability, other guest
modes, or even the complete Identification obligation.
[Intel SDM, CPUID register order and flags](https://intel.github.io/SDM/instruction/CPUID.html).

On the exact signed input, the explicit diagnostic retires CPUID at
retirement 52, leaving EFLAGS unchanged and EIP `0x01b5ef0b`.
The signed CMP EAX,1 then retires at 53 with CF=1 and EIP `0x01b5ef0e`.
The next signed branch would reject the CPU at `0x01b5efe6`; it is
not executed here. Neither this diagnostic nor the 51-instruction
ordinary checkpoint qualifies the CPU for Linux. Inputs are not
modified in either case.

The audit names the missing rules separately. An observation from a narrow
family is not evidence for its complete mode matrix.

| Required capability | Independently checkable obligation |
| --- | --- |
| Identification | Exact guest CPUID transition and a bound identity/leaf manifest. |
| x87 | x87 register and memory state, extended arithmetic/status, FP mode gates, and architectural exceptions. |
| MSR | Guest-owned indexed register file with privilege, valid-bit and failure semantics. |
| PAE | Control-register transitions, 32-bit PAE table walk, permission and page-fault state, and accessed/dirty updates. |
| CMPXCHG8B | One authorized 8-byte read/modify/write, no partial failure, exact register pair and ZF; atomicity in every advertised sharing scope. |
| CMOV | Complete condition/width/mode and memory-exception matrix, plus FCMOV and FCOMI when x87 is advertised. |
| FXSR | Mode-gated save/restore image, complete owner-buffer authority and precise rejection. |
| SSE / SSE2 | XMM single, double and integer instruction families, exact FP controls and faults. |
| Long mode | EFER and paging activation, page walks, address checks, code-segment transition and long/compatibility execution in this same owner. |

The existing owner now verifies the bounded CMOV subfamily in flat
protected32: all 16 condition encodings, 16-/32-bit destination widths,
default 32-bit addressing, register or authorized RAM source. It samples
the source in the standard checked evaluator and observes the exact
post-prefix flags. A false predicate still requires the complete
memory-source read. A denied read cannot commit the instruction; a legal
false read retires without writing the destination. Tests cover all
2,048 combinations of condition, five branch-status flags, width and
source class, plus denied, aliased and RAM-end controls. This scoped
witness does **not** install the platform CMOV feature. There is no
long-mode CMOV path or FCMOV/FCOMI claim here.

There is also a bounded CMPXCHG8B transaction in flat protected32,
for bare and LOCK-prefixed operands with default 32-bit addressing.
The address sampler uses the same checked tree. The owner checks the
entire eight-byte read/write span in ordinary RAM **before** comparing,
then writes the whole replacement on a match or the whole old value
on a mismatch. It publishes EDX:EAX when the comparison fails, changes
only ZF and leaves other flags and their undefinedness intact. Neither
a denied final page nor an unfunded operation publishes partial state.
The successful observation always commits eight read and eight write
bytes, including write-back when the contents are unchanged.

This is atomic in the exclusive private owner even across two backing
pages. Shared or device memory, paging, guest faults, split-lock
configuration and other CPU modes are not admitted by this witness.
A mismatch is tested to materialize the two written private pages
without altering another owner. The 36 placement/encoding/branch/
budget combinations also preserve the preceding quiet prefix and
adjacent bytes. An independent aligned native x86 oracle agrees on
memory, EDX:EAX and ZF for all 512 cases; it is not used for guest
execution or identifying a virtual CPU. The narrow rule does not
advertise CX8. The exact Debian stop **still precedes CPUID**.

One missing rule suffices to reject a requested capability bundle.
The Lean audit proves that condition in both directions for the
declared obligations. The CX8 theorems prove pair projection, the mask,
and that both outcomes commit a write only after authority. They do
not prove full ISA coverage or shared memory ordering. The architecture
dependency chain for broader progress is guest faults and control
registers, then PAE/EFER and the same owner's paged mode transition.
The intersection of the missing rules for all nine mandatory hardware
capabilities is guest `SynchronousExceptions`. The identity diagnostic
does not fill that rule or qualify a hardware capability. Each family
also keeps its own state/operation obligations. Neither host CPUID
nor an old CPU implementation supplies that evidence.

## Same-ring Protected32 delivery of a proven fault

There is a separate synthetic acceptance witness for CPU exception delivery.
A bare UD2 in the admitted unpaged CPL0 mode supplies architectural
`InvalidOpcode`, vector 6, with no error word. Its saved EIP is the instruction
that faults, not fallthrough. A decoder refusal, a missing CPUID manifest,
or an unsupported mapped memory effect is **not** an architectural fault.
The checked quiet prefix remains committed in either case.
[Intel SDM, UD2](https://intel.github.io/SDM/instruction/UD.html).

The verifier checks the live eight-byte IDT slot at `IDTR.base + 8*6`
through its inclusive limit and owned RAM, and admits a present 32-bit
interrupt or trap gate. The target binds the selected eight-byte GDT
descriptor, not the cached old CS. The scope is flat, present ring-0
nonconforming 32-bit code and the existing flat writable stack. The
target descriptor's A bit must already be set, so this slice does not
hide the case where delivery sets A before a later fault. The entire
12-byte stack extent is authorized as one write before publication;
overlap with fault bytes, gate, or target descriptor is a separate
refusal. An already active MOV SS shadow is outside this slice.

The stored frame at new ESP, in ascending address order, is faulting
EIP, zero-extended old CS, and saved EFLAGS with RF set. Entry clears
live TF, NT, VM and RF. It also clears IF for an interrupt gate but
preserves IF for a trap gate. The saved flags must be determined
except for RF, which is replaced by the architectural saved value;
an undefined AF from XOR is refused rather than written as known zero.
[Intel event operation and 32-bit frame](https://intel.github.io/SDM/definition/Handle_Vectored_Event.html);
[Intel SDM, saved RF for faults](https://cdrdv2-public.intel.com/843857/253669-sdm-vol-3b-dec-24.pdf#page=153).
The owner commits the whole frame, handler CS:EIP, ESP, and live flags
together. Delivery consumes the paid fault attempt but does not retire
UD2, and its receipt remains visible even at the exact budget cut. The
handler is fetched only on a later grant. A denied delivery preserves
the complete prior prefix and does not deliver a second exception.
The cut counts 16 descriptor bytes read and 12 frame bytes written
only on delivery; it does not count checking and fetch traffic.

No guest fault is injected into the signed installer. At the actual
ordinary 51-instruction stop, the live IDTR is `0x01b95280/0x00ff`.
A read-only probe found vector 6 and vectors 0, 13 and 14 empty; vector 29
was the only nonzero slot. The ordinary and identification-only signed
diagnostic cuts are unchanged. The synthetic delivery result is not
evidence of a signed-installed exception path or of a full
`SynchronousExceptions` capability. Nested failures, error-word vectors
and their priorities, CR2/#PF, paged frames, privilege/stack switches,
external events, and general fault generation are not claimed.

### Same-owner return from a three-word exception frame

The one-byte `CF` in flat, unpaged Protected32 is the typed interrupt
return form of the same checked stack-return projection. At the funded
cut, the verifier matches projected ESP and ESP+12 to the nonwrapping
owned interval. It reads EIP, the low 16 bits of the selector slot, and
the EFLAGS image. The chosen live GDT descriptor must be present,
nonconforming, flat 32-bit CPL0 code with A already set. The cached
original CS is not a substitute for this read. In this same-privilege
form there is no fourth stack word and no SS reload.

The CPL0 writable EFLAGS projection includes RF and VIF/VIP, unlike
POPFD. The latter two are inert here (CR4.VME=PVI=0). Reserved bits
stay unchanged; written bits cease to be undefined. TF, IF, NT and a
saved VM bit leave this closed profile, as does an unknown or changing
ID bit. This rejects the distinct return shape rather than silently
ignoring a saved VM bit. CET, the MOV SS shadow, any NMI source or
blocking state, task return, and all paged/privilege-changing IRET
forms are outside scope.
[Intel SDM, protected same-privilege IRETD](https://cdrdv2-public.intel.com/858446/253666-088-sdm-vol-2a.pdf#page=651);
[AMD64 APM, resume flag](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24593.pdf#page=115).

A successful return publishes CS:EIP, ESP and flags together, retires
once, and counts 20 bytes read (frame + descriptor), no stores. Even
at the exact budget it does not fetch the target. A refused return
publishes no return state and retires zero beyond a completed prefix.
This is an admission refusal, not hardware exception delivery or a
claim about intermediate state on a real IRET fault. With no debug
source, the live RF in an accepted return is observable at that cut;
the first subsequently completed ordinary instruction clears it.
Zero fuel or refusal of that next instruction does not consume it.

A synthetic UD2 test uses real guest instructions in its handler to
read and advance the saved EIP, then returns via IRETD. It exercises
the untouched selector and flags, including RF, contiguous and
cross-page frame storage, split grants, and subsequent retirement.
A second handler deliberately leaves the saved PC unchanged and
observes another delivery with no UD2 retirement. These cases do not
modify the signed installer or advance either measured stock cut.

### Observing the checked conditional successor

The flat unpaged owner now admits both plain rel8 and rel32 Jcc through
one normalized conditional effect. The checked transfer supplies the
same post-prefix flags used by split grants. For each condition the
same x86 predicate used by the other instruction families reads at most
three status bits. Enumerate only the unknown bits in that mask (at
most eight completions). A uniform predicate gives the next EIP;
otherwise two completions with the same known bits and opposite
outcomes explain the refusal. If fallthrough equals the taken target,
there is no conditional observation to make in this profile. Unknown
AF never contributes. This does not add any debug/trace source, classify
unknown instructions as faults, or take a paged or long-mode branch.
[Intel condition table](https://intel.github.io/SDM/definition/Condition_Holds.html);
[Intel SDM, EIP-relative conditional transfers](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=196).

The target is the low 32 bits of the shared signed relative calculation,
a separate next instruction address, not a request to fetch it within
this cut. A successful funded branch retires once with no architectural
operand reads or writes. An ambiguous funded branch publishes only
its already-retired prefix and the refusal; it does not guess a flag
value or retire the branch.

With the same explicit IdentityOnlyV1 profile, `--identity-rejection`
funds the signed JB at `0x01b5ef0e` to its checked target
`0x01b5efe6` (retirement 54). The untouched POPFD/MOV/RET sequence
really returns EAX=1 from `verify_cpu` (57). The caller's TEST/JNE
actually reaches the signed halt site at `0x01b5eef7` (59). HLT is
not retired. This checks a real CPU rejection, not a successful boot.
The original identity-only cut still ends immediately after signed
CMP at 53; the ordinary no-profile run still stops at 51.

### A no-wait x87 control projection

The flat unpaged profile admits bare FNINIT, FNSTSW AX, and FNSTCW
m16 through one x87 control observation. Before lowering an operand
address, CR0.EM or CR0.TS selects the ordinary #NM fault. MP and NE
do not select this no-wait gate. Vector 7 uses the same checked
no-error-word frame and nonretirement as the preceding fault slice.
Scopes without the exact vector, frame, and descriptor authority
still refuse delivery. An unrecognized opcode is not turned into #NM.
[Intel SDM, vector 7 and no error word](https://cdrdv2-public.intel.com/825743/325462-sdm-vol-1-2abcd-3abcd-4.pdf#page=3209).

The boot handoff does not initialize an x87 register bank. FNINIT binds
control word 0x037f, status 0, TOP 0 and all tags empty. This projection
does not fabricate the old physical 80-bit register values or a
complete saved pointer/state image. FNSTSW copies the known status
into only AX. FNSTCW stores the known control word into exactly two
authorized little-endian bytes. The observations then mark x87
C0/C1/C2/C3 undefined, so a repeated full-status read refuses if
these bits are not known. It does not encode one native machine's
representative value as a guarantee. A denied memory check publishes
neither a partial store nor the subsequent condition-mask update.
[Intel FNINIT](https://intel.github.io/SDM/instruction/FINIT-FNINIT.html);
[Intel FNSTCW](https://intel.github.io/SDM/instruction/FSTCW-FNSTCW.html);
[Intel FNSTSW](https://intel.github.io/SDM/instruction/FSTSW-FNSTSW.html).

Ordinary native x87 operations independently witness the reset
projection, unchanged high EAX, and both observed words. Only the
synthetic guest owner sets CR0.EM/TS: its real MOV CR0 and LIDT
instructions drive the #NM case. A second synthetic case clears TS
in a real guest handler, uses IRETD to the saved fault PC and retires
the original FNINIT only on retry. No fault is injected into the
signed installer. The ordinary 51 and explicit CPU rejection 59
cuts are unchanged. FWAIT, #MF, the x87 value stack and arithmetic,
FXSAVE/FXRSTOR, SSE gates/full effects, and their CPUID feature
bits remain outside this slice.

## Control-register setup and the first paged cut

The installed unpaged owner permits CPL0 MOV to/from CR0/CR3/CR4 and
the ordinary EDX:EAX/ECX form of RDMSR and WRMSR at the single EFER
index `0xc0000080`. The byte decoder uses one typed control effect;
the standard checked transfer supplies the post-prefix GPR/flag
projection. The verifier prepares one register update, then the owner
publishes the update and EIP only on a funded success. Reads change only
their destination, writes change only their control field, and neither
touches RAM or flags. A denied attempt changes no part of that
instruction; the already funded quiet prefix may still publish.

The closed stage requires PE=1, PG=0, cached CS.L=0, flat ring0
segments and the prior event exclusions. CR0 keeps ET=1 and admits
only PE/MP/EM/TS/ET/NE/WP/AM. CR4 admits PAE alone, CR3 is a
4-KiB-aligned low-32-bit value without cache/PCID bits, and EFER admits
LME alone. LME can be set before PAE because paging is off. LMA
remains zero and cannot be supplied by software to this stage.
The CR3 value may even be outside the board's RAM: writing it does
not read a table, authorize a single byte, or pre-load PDPTEs while
PG is zero. Legal x86 encodings/values outside this declared slice
are not necessarily architectural faults.

The later instructions of the signed input are available as static
bytes, not reached execution. It reads CR4 at `0x01000076` and writes
it at `0x0100007c` after setting PAE. It constructs an initial four-level
table with 2-MiB leaves and loads CR3 at `0x01000103`; it reads/writes
EFER at `0x0100010b/0x01000111` around the LME set. LLDT/LTR are at
`0x01000115/0x0100011d`. The ordinary activation path requests
CR0=`0x80050033` at `0x01000142`, still in the old CS. The following
`RETF` at `0x01000145` fetches in compatibility mode with paging active
before it can load the 64-bit code descriptor at selector `0x10`
(GDT bytes `ff ff 00 00 00 9a af 00`, L=1 and D=0). This sequence
does not imply that other optional branches or physical addresses
are supported.

Setting PG in the admitted control state distinguishes legacy 32-bit
paging, legacy PAE paging and four-level IA-32e paging. LME=1 without
PAE is rejected separately. On the IA-32e request, the one funded
control effect publishes CR0.PG and hardware EFER.LMA together.
It reads no table and preserves the cached CS and the unusable TR.
No LTR/task switch is installed, so a loaded task register is not
a case this transition claims. Legacy paging remains uninstalled.

The unchanged CS yields **32-bit compatibility** at the next EIP,
not 64-bit code. The next funded fetch walks the same owner's live
physical table bytes before touching instruction bytes. It checks
the address, every visited ordinary-RAM entry, the present bit and the
per-level address/flag mask. The leaf selects a 4-KiB or 2-MiB
physical mapping, but the current grant fetches from just that
authorized **4-KiB instruction window**. Its code page must be
disjoint from all entries' physical table pages. Each successful
ordinary fetch sets A on its path, leaves D unchanged, and uses no
translation cache. Exactly three entry reads for a 2-MiB leaf or
four for a 4-KiB leaf are tested, with at most one A-byte write per
visited entry. That does not bound the cost of all owner RAM lookups,
compilation, or execution. The current CPL0 fetch has NXE/SMEP/SMAP
off, no PCID or LA57, and only cache-default tables and leaves.
A denied walk names its first reason before trying any code or
publishing these prepared marks. That is a refusal outside the
successful-fetch contract, not a delivered hardware page fault
or a claim about A/D side effects during a fault.

The compatibility profile uses the shared quiet source and the same
typed far-return observation, now with paged operand authority.
A bare same-CPL RETF consumes two four-byte stack slots from the
old 32-bit SS/ESP view. It builds the target from the low dword and
selector from the low half of the second slot; the high half is not
an input to the result. The full eight-byte footprint and the six
meaningful bytes must visit the same pages. This admits an actual
two-page frame without requiring a page that would be read only for
selector padding: the published manual describes a full dword
selector pop, while Intel's instruction-model preview separates
the 16-bit read from the four-byte advance. No differing access
on a padding-only page is claimed here.
[Intel SDM, same-privilege IA-32e RET](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=1861);
[Intel RET instruction model](https://intel.github.io/SDM/instruction/RET.html).

The GDT slot is an aligned eight-byte linear span under the
existing GDTR limit. The selected descriptor must be non-null GDT,
present, a readable nonconforming ring0 code segment, and have
L=1/D=0. The admitted profile also keeps the flat descriptor
base and limit of the boot tuple. If its A bit is clear, the
whole descriptor write is separately authorized under the same
paged owner: at CPL0 with WP=1 every visited R/W bit must allow
the write. Only descriptor A changes; its mapping's leaf D is set.
If A was already set, no write permission, descriptor write,
or D update is needed. All successful walks contribute A, merged
by physical byte. The prior operands and code do not alias any
tables sampled by this transaction, and the descriptor write
cannot modify the current code window. A complete valid result
publishes cached CS, unsigned target dword, and ESP+8 together.
It does not fetch the target in the return cut. A new funded
cut must bind the target with the 64-bit profile documented below.
[Intel SDM, paging and accessed/dirty bits](https://cdrdv2-public.intel.com/843856/253668-sdm-vol-3a-dec-24.pdf#page=147);
[Intel segment-access update model](https://intel.github.io/SDM/definition/Set_Segment_Access_Bit.html).

A failed return admission publishes no staged **operand** A/D
updates, no descriptor write, and no return register changes.
The earlier funded quiet prefix and A bits of the successful
instruction fetch remain. This is not a guarantee about which A
bits hardware may set on speculative/partially completed walks,
a first hardware exception when multiple accesses can fail, or
the hardware's fault delivery, CR2, error code or stack.
Padding-only pages, unaligned descriptors, invalid or different
CS modes, LDT, privilege-changing returns, wider/immediate
forms, instruction/table aliasing, ordinary paged data effects,
LLDT/LTR, and broader 64-bit effects are outside this bounded
return slice.

The unchanged synthetic control test reaches 16 retirements with
17 initial grant sizes. The paged RETF exercise verifies 27
combinations of grant, frame placement and descriptor authority,
plus the 4-GiB low-stack wrap and a 2-MiB fixture with the stock
stack/GDT positions, RETF byte, frame and descriptor shape. That
fixture uses an intentionally **different** physical mapping to
test the walk and merge the stack/GDT marks on one leaf. There are
nine typed denials and two cross-access alias denials, with
separate mapping failures and snapshot checks. The cut's 16 read
bytes are the eight-byte frame footprint and eight-byte descriptor;
written bytes are eight or zero. The extra table accesses are
not credited as retired guest work or a speed result.

Neither synthetic path edits nor bypasses the signed image.
The actual signed run still stops at retirement 51,
EIP `0x01b5ef09`, before its first CPUID. No CPU identity, CPUID feature
bit, later kernel execution, or long-mode runner is supplied here.

## First 64-bit quiet window

For the normal 64-bit entry at `0x01000200`, the untouched signed
kernel contains `fc fa 31 c0 8e d8`: CLD, CLI and XOR EAX,EAX,
then MOV DS,AX at `0x01000204`. Only the first three belong to the
quiet prefix. The fourth is a separately checked segment effect,
not a request to use the 32-bit path. CLI runs on the declared CPL0/IF=0
profile; CLD explicitly clears DF. XOR defines the full RAX as
zero, clears CF/OF/SF, sets ZF/PF, and records AF as undefined,
with zero only as the canonical undefined-AF representative.

The `CS.L=1, CS.D=0` owner reuses the same four-level fetch
authority and one Compiler/Verifieder/Execution transfer. The
shared x86 decoder supplies 64-bit semantics, including REX and
the distinct 16-/32-/64-bit destination policies. A Long64
window uses sixteen GPR lanes. At the compatibility handoff
only the low 32 bits of the old eight GPRs are bound; the rest
are undisclosed. `long_registers()` returns each value's known
low width. A zero representative in the transfer is not a
statement that a missing high bit was zero on the CPU.
[Intel SDM, GPR width and mode transitions](https://cdrdv2-public.intel.com/825743/325462-sdm-vol-1-2abcd-3abcd-4.pdf#page=77);
[AMD64 APM, high bits across mode changes](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24592.pdf#page=64).

The admission works on coefficients, not on a list of register
opcodes. When an input is known to its lowest k bits, its unseen
part is a multiple of 2^k. An affine coefficient c is invisible
through the requested h low bits exactly if 2^h divides
c·2^k. In the bit-linear basis the requested coefficient mask
must have empty intersection with unknown bits. With independent
unknown inputs, a violating term supplies two completions that
change the observation. In a register row the width is that of
the newly defined destination bits. A dword write must define
all 64, while a word write preserves the prior upper state and
only adds knowledge of the written low bits. Flag rows must
likewise determine the full selected flag input width. A missing
input, an unavailable algebra and an architecturally observable
effect are distinct stops.

The tested grant does not look into the next 4-KiB mapping,
even if a multi-byte encoding starts at the end of its admitted
page. A fresh budget grants a fresh mapped window. The current
owner retains a low-32-bit PC and requires a representable window
end. Wider RIP, IDT/interrupt delivery, and arbitrary 64-bit
execution are not admitted.

## Visible Long64 segment loads

MOV to a data segment takes a checked low-16 selector from the
same transfer as its quiet prefix. An unknown high half is harmless;
an unknown selector bit is not. Accepted register forms are bare
`8e /r` or Long64 REX.B extending the source. A null selector has
index zero and TI zero. For DS, ES, FS and GS its visible value
is committed without reading the GDT. SS also needs CPL below 3
and RPL equal to CPL; this owner has checked CPL0. MOV SS publishes
the following-boundary shadow. The next admitted retirement consumes
it, and a repeated MOV SS during the shadow is outside this profile.
CS loads, memory-source forms, and general privilege changes are out.

`Segments::selector` discloses the visible selector; `Segments::get`
discloses a bound descriptor, not an invented zero cache. A null
FS or GS load does not supply a base or authorize an address using
it. Vendors and profiles can differ on the hidden state. An
independent nonzero old base gives a concrete witness: clearing and
retaining it have the same visible selector and different addresses.
This scope admits neither those base reads nor FS/GS address access;
it is not a claim of complete Intel or AMD mode semantics.
[Intel SDM, MOV and long-mode segmentation](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=1314);
[AMD64 APM §§4.5.1–4.5.3](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24593.pdf#page=140).

A non-null selector can reload an aligned, present, flat ring-0
writable-data descriptor inside the current GDT limit. Its address is
checked through the same owned paging transaction as paged RETF, not
the unpaged route. With A already set, an authorized read is enough.
When A is clear, authority covers all eight descriptor bytes and
supervisor CR0.WP; publication changes only A and authorized paging
A/D marks. The cut reports 8 operand bytes read and 0 or 8 written,
excluding the page walk. A refused effect leaves its descriptor,
data-walk marks, cache, and PC unpublished, but preserves earlier
retired quiet work and already authorized fetch A. LDT, other descriptor
profiles, alias and nested-shadow cases are not hardware fault claims.

The normal signed-image entry bytes are exercised only in a synthetic
nonidentity owner after checked paged RETF. Nine instructions retire:
CLD, CLI, XOR EAX,EAX, the five null loads and RIP-relative LEA
setting RBP to `0x01000000`. The next instruction is
`8b 86 30 02 00 00` at `0x01000215`, a paged dword read from
RSI+0x230. With the 32-bit handoff alone its address is unproved.
This does not advance the actual untouched signed boot:
it still stops at retirement 51 at the earlier CPUID.

## Long64 paged register loads

A normalized ordinary memory load projects its entire effective
address before publication. Its decoded result width determines the
number of bytes, not the width of the address. An affine address
`base + displacement` has no kernel with the other terms fixed:
adding the displacement modulo 2^64 cannot conceal any changed bit.
The row criterion thus rejects an unbound high base even for a dword
load. A wholly determined RIP-relative or scaled-index address is
handled by the same effect.

The 32-bit Linux entry contract for this signed image binds ESI,
not RSI. In the exact startup bytes, CR0 is written at `0x01000142`
and the following RETF at `0x01000145` changes the code mode, not
RSI. None of the nine admitted Long64 entry instructions writes RSI.
A 32-bit register operation in protected or compatibility mode does
not provide a Long64 zero-extension proof. The direct 64-bit Linux
entry is a separate contract and is not substituted here.
[Linux x86 boot ABI](https://docs.kernel.org/arch/x86/boot.html#bit-boot-protocol);
[Intel SDM, 64-bit GPR semantics](https://cdrdv2-public.intel.com/835781/325462-sdm-vol-1-2abcd-3abcd-4.pdf#page=77);
[AMD64 APM §3.1.2.4](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24592.pdf#page=64).

The two completions `0x9000` and `0x100009000` agree on ESI but
address the distinct canonical words `0x9230` and `0x100009230`.
They can both be mapped and return different values. The owner
stops at `OutsideLongProjection` before either data walk. In two
separate synthetic runs, real Long64 MOV instructions define the
entire RSI first. The same six read instruction bytes then load
`0xfedcba98` and `0x12345678`, respectively, and retire with next
PC `0x0100021b` (DEC EAX, still outside this slice). These are not
continuations of the signed stock run. A concrete platform could
bind the full register bank by a declared and verified reset plus
transition contract, or supply an independently authenticated full
register receipt at the exact post-transition cut. A recorded
pre/post pair without a general transition contract certifies only
that exact execution; no universal x86 zero-extension property follows.

The paged operand uses the same exclusive owner from validation
through publication. For 2, 4 or 8 bytes the declared nonwrapping
span touches at most two 4-KiB windows. Access checks each window
through the live tables before reading operand contents. The sampled
address remains 64-bit, including high canonical addresses. Each
admitted 4-KiB page uses four table entries and a 2-MiB leaf uses
three. Success publishes only authorized data A marks, never D.
The loaded register, its known width and the next PC commit together:
Word preserves the unwritten lane, Dword defines zero in the upper
32 bits, and Qword defines the whole lane. The cut counts only
operand bytes. If the span, a walk, or an alias check is denied,
no data-walk marks or destination write is published, but any earlier
retired quiet work and fetch marks remain. This bounded behavior is
not architectural exception delivery or all hardware walk side effects.

## Replay

Use the original signed 13.8 installer tuple and its
[WIP37 immutable manifest and authentication steps](https://github.com/elysia090/os-length3/blob/19704dfdc19f414476c1a7536b19df43d053082b/ricebox/sods/test/machine/debian/README.md).
The [Debian snapshot](https://snapshot.debian.org/archive/debian/20261123T000000Z/dists/trixie/)
resolves that time to `20261122T203011Z`. Qualification verified all
seven file lengths and SHA-256, the three pinned public-key signatures
over InRelease, the signed checksum-list link to both boot files, and the
original init/debug helper members of the initrd without unpacking it.
No input, key, or log is bundled here. The example rechecks exact lengths
and SHA-256 before handing bytes to the existing runtime API; it does not
replace the independent archive signature check.

```sh
cargo test --release --locked --offline --all-targets
cargo build --release --locked --offline --lib --target wasm32-unknown-unknown
lean -DwarningAsError=true proof/ProtectedFlags.lean
lean -DwarningAsError=true proof/CapabilityContract.lean
lean -DwarningAsError=true proof/ProtectedControl.lean
lean -DwarningAsError=true proof/ProtectedFetch.lean
lean -DwarningAsError=true proof/ProtectedFar.lean
lean -DwarningAsError=true proof/ProtectedLong.lean
lean -DwarningAsError=true proof/ProtectedLongSegments.lean
lean -DwarningAsError=true proof/ProtectedLongRead.lean
lean -DwarningAsError=true proof/ProtectedCpuId.lean
lean -DwarningAsError=true proof/ProtectedException.lean
lean -DwarningAsError=true proof/ProtectedInterruptReturn.lean
lean -DwarningAsError=true proof/ProtectedCondition.lean
lean -DwarningAsError=true proof/ProtectedX87Control.lean
cargo run --release --locked --offline --example stock_boot -- "$DEBIAN_INPUTS"
cargo run --release --locked --offline --example stock_boot -- "$DEBIAN_INPUTS" --identity-only
cargo run --release --locked --offline --example stock_boot -- "$DEBIAN_INPUTS" --identity-rejection
```

The Lean theorems check the zero-extended carrier and flag-lane
projection, and low-32 equality for sign-extended displacement and each
scaled index (1, 2, 4, 8). They also check that sampling the two store
columns preserves the architectural prefix, and the low-32 CALL
address and relative-target equations, the low-32 POP increment and
the loaded-ESP alias publication. The six-byte theorem checks the
little-endian field split. The segment theorems check all other bits
are preserved by A, that setting A twice is redundant, the inclusive
eight-byte slot limit in both directions, and that the retirement
shadow composes across any grant split. The return theorems check
frame extraction, including the ignored selector halfword, low-32 ESP
advance, a two-word push/return round trip, and sign-extended push
immediates. The logical projection theorems check the combined mask
formula, canonical undefined AF, basis intersection in both directions,
and the carry witness that excludes the displacement-4 address from
the per-bit projected family. The flag stack theorems check the saved
image, unchanged reserved and virtual fields, the writable projection
and the exact identification-bit guard. These theorems do not prove
the entire x86 refinement, OpenPGP, physical
memory, x86 decoding, or the Linux machine as a whole.
The execution acceptance here is the stock-byte Rust retirement witness with
separate synthetic mode, privilege, memory-owner and page-boundary controls.
Hardware KVM and boot-to-shell remain unverified for this implementation.

Primary specifications: [Linux x86 direct boot](https://docs.kernel.org/arch/x86/boot.html#bit-boot-protocol);
[Intel SDM instruction reference](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html);
[Intel SDM Vol. 3A §3.4.5.1, segment types/accessed bit](https://cdrdv2-public.intel.com/874249/253668-090-sdm-vol-3a.pdf#page=101);
[Intel SDM Vol. 3A §7.8.3, MOV SS inhibition](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=3343);
[Intel SDM Vol. 2B, RET](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=1856);
[PUSHFD](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=1813);
[POPFD and EFLAGS bit table](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=1693);
[Intel CPUID EDX feature table](https://cdrdv2-public.intel.com/671200/325462-sdm-vol-1-2abcd-3abcd.pdf#page=839);
[Intel CMPXCHG8B transaction semantics](https://cdrdv2-public.intel.com/782156/325383-sdm-vol-2abcd.pdf#page=320);
[Intel CMOVcc source and result semantics](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=859);
[AMD64 system programming manual](https://docs.amd.com/v/u/en-US/24593_3.44_APM_Vol2).
