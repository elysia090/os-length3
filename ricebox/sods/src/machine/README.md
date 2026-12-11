# Machine physical memory and x86-64 translation

This is the full-machine memory component, not the standalone ELF address space
or TSLinux. The optional [machine CPU](cpu/README.md) executes guest code using
this same memory owner. The explicit [RAM/serial board](devices/README.md#select-a-board-ram-uart-pc-v1) has no block controller. The [protected Linux entry](boot/README.md) can run the start of an unchanged bzImage; a full Linux boot has not been demonstrated. RAM, four-level page walks, access rights
and scalar memory retirement are implemented in Wasm, with no host imports.
`ram.c` alone converts a **checked physical range** to local bytes; `paging.c`
resolves a guest linear address against real 64-bit table entries; `access.c`
checks and retires an operand. The raw linker-exported Wasm memory is visible
to its trusted instantiator, not the guest or a sandbox against its embedder.

## Machine contract

Four-level IA-32e with canonical 48-bit linear addresses, 36–52 physical bits,
4 KiB/2 MiB/1 GiB pages, NXE on, and CPL 0 or 3. R/W and U/S intersect across
all levels; XD at any level prohibits fetch but not data reads. A supervisor
may write a read-only page only with CR0.WP clear. SMEP, SMAP, protection keys,
PCID, global cache entries and five-level paging are off. Alignment checking is
disabled (no CPL3 #AC); ordinary unaligned scalars use the same paging rules.
No segments, implicit
stack accesses, DMA, shared/multicore memory, exception dispatch or devices are
claimed. Ordinary scalar memory is not LOCKed or guaranteed inter-CPU atomic.

| Wasm port | Contract |
|---|---|
| `initPhysical(frames:i32,physicalBits:i32)` | Own one initially zero RAM region, 1–262,144 frames. Invalid size/width, repeat initialization or failed growth leaves state unchanged. |
| `putPhysical8/64(gpa:i64,value)`, `getPhysical8(gpa:i64)` | Little-endian physical RAM. Check the complete range; no truncation or partial store. Setup/physical writes return 1 or 0. |
| `selectPageRoot(frame:i64)`, `invalidateLinear(va:i64)` | Select an aligned resident PML4; reload flushes all cached translations, including the same root. Invalidate one canonical address in the selected root, including the **whole huge leaf** that contains it; do not evict colliding unrelated tags. Refusal returns 0 without changing state. These are CPU-owner operations, not instruction emulation. |
| `translateRead(va:i64)`, `readLinear8(va:i64)` | Supervisor data-read translation or value, respectively. A mapped GPA may lack RAM: translation returns the GPA but the read returns −5. |
| `readOperand(va,width,cpl)`, `writeOperand(va,width,cpl,wp,value:i64)`, `fetchBytes(va,width,cpl)` | Width 1/2/4/8; CPL 0/3; WP 0/1 where relevant. Return 0 on success. A read/fetch puts the little-endian word in `lastValue():i64`; failure leaves this word and the entire data payload unchanged. Fetch only bytes the decoder actually needs; this port does not execute them. |
| `faultVector()`, `faultError()`, `cr2():i64` | The last linear operation’s vector/error (zero when none). Only #PF replaces CR2. No exception frame is synthesized here. JS callers interpret i64 addresses/words as unsigned bit patterns. |

Negative statuses: −1 no selected root; −2 noncanonical (#GP 13); −3 nonpresent
(#PF); −4 reserved entry (#PF); −5 no physical RAM (a bus/device boundary,
**not** #PF); −6 page permissions (#PF); −7 invalid host API argument (not an
x86 exception). #PF error bits expose present/protection, write, user, reserved
and instruction-fetch. Entries are tested for present before reserved; final
combined permissions are tested **after** the structural walk, not at the first
restrictive ancestor.

For a scalar data MOV, check canonicality of first and last address before any
page walk; a decoder’s fetch window, by contrast, is checked in address order.
For a split data operand, settle both pages’ virtual permissions before
consulting the first physical device span: a later #PF can win over an
unbacked first GPA. A decoder must obtain its initial bytes before requesting
more. Fetching from a physical device is outside this RAM-only profile.
Check at most two leaves and **both full physical spans** before returning any load bytes or writing any data.
A successful translation sets A on its path; a write translation sets D on its
leaf, never on an intermediate entry. These metadata changes are not a payload
commit: an authorized first page of a split store can become dirty even when
the next page faults and **no** guest byte is written. This implementation
does not set new A/D bits in an independently rejected walk. Architectural
side effects on failed/speculative accesses can vary by processor. Page-table
edits and clearing A/D must be followed by the appropriate invalidation before
relying on changed translations or re-observing A/D.

## Work and evidence

Each of three page sizes has 32 direct-mapped rows: full virtual tag, physical
frame, root epoch, physical leaf handle, aggregate rights and cached dirty bit
(3,072 bytes on wasm32). A hit uses at most three tag probes, no page-table
walk, and one permission decision covering the requested range up to the end
of its leaf. A first authorized write after a read hit can set the cached
leaf's D without another walk. A cold successful walk reads 4/3/2 entries.
A data operand wholly inside a huge leaf stays one lookup even across a 4 KiB
boundary. A split is bounded at two lookups and never walks both pages twice.
Root reload advances an epoch in O(1), clearing 96 tags only at 64-bit wrap;
selective invalidation tests three slots. Collisions can cause new cold walks.
`walkCount`, `translationHits`, `pageTableReads`, `accessDirtyWrites` count
the model's work, not internal processor TLB events or wall time.
`pageTableReads` counts 64-bit walk reads; a first write hit can separately
read/modify the low A/D byte once. Already-dirty hits do not touch that byte.

Run from the repository root (Node, Make, offline wasm32 C compiler; set e.g.
`WASM_CC=/path/to/wasi-sdk/bin/clang`):

    make -C ricebox/sods check-machine-memory
    make -C ricebox/sods check-machine-kvm

The first gate uses actual Wasm, a specified GPA layout and counters. The second
requires an x86-64 Linux KVM device and a C compiler; it fails if unsupported.
Wasm and KVM receive the same physical input. A vCPU executes ordinary MOVs
and real control transfers (including CPL3, an IDT and an exception stack),
and a separate guest sequence actually writes a PTE and executes INVLPG.
The probe checks exception frames/CR2, bytes and real instruction outcomes.
A noncanonical MOV is not accepted merely because KVM_TRANSLATE suggested a
GPA; an unbacked leaf must exit to MMIO, not read invented device data.

References: [Intel SDM, vol. 3, §§4.5–4.8 and 4.10](https://cdrdv2-public.intel.com/922486/325384-092-sdm-vol-3abcd.pdf);
[Linux KVM API](https://docs.kernel.org/virt/kvm/api.html).
