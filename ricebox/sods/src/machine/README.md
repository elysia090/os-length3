# Machine physical memory and x86-64 translation

This is the full-machine memory component, not the standalone ELF process map
or TSLinux. It owns guest-physical RAM. `paging.c` follows the guest’s actual
64-bit entries starting at a selected physical CR3 frame; `ram.c` alone turns a
checked physical range into a local byte span. The Wasm module imports nothing.
It does **not** yet run Linux or supply a complete CPU, devices or user-mode ABI.

**Read profile.** Four-level IA-32e paging, canonical 48-bit linear addresses,
36–52 physical address bits, 4 KiB / 2 MiB / 1 GiB leaves, NXE on. This is a
supervisor **data read** with SMAP, protection keys, PCID and global caching off.
Segment translation, writes, instruction fetch, page-level permissions across
access types, complete A/D fault behavior, selective invalidation and exception
delivery are separate responsibilities. A walk marks the low-byte A bit of
each accepted present entry, not D. These are not claims about precise side
effects of every failing or speculative access on a physical CPU.

| Wasm port | Effect |
|---|---|
| `initPhysical(frames:i32, physicalBits:i32)` | One zero-filled RAM region, 1–262,144 4-KiB frames; rejected size, width, second init or failed growth leaves state unchanged. |
| `putPhysical8/64(gpa:i64,value)`, `getPhysical8(gpa:i64)` | Little-endian guest physical RAM, full checked extent, no partial store or address truncation. Initialization, root choice, and stores return 1/0. |
| `selectPageRoot(frame:i64)` | Select a complete, aligned, resident PML4 frame. A successful load, even of the same root, invalidates all old model translations; refusal does not. |
| `translateRead(linear:i64)`, `readLinear8(linear:i64)` | Return a GPA or data byte respectively. Failures: −1 no root, −2 noncanonical, −3 nonpresent, −4 reserved entry, −5 unbacked physical RAM. A valid leaf can name a GPA without a device: resolution succeeds but reading it returns −5, never manufactured zero. |

Address translation is performed by Wasm, not by lifting a guest VA into an
embedder pointer. The raw module’s linker-exported linear memory is visible to
its **trusted instantiator**, not a guest address space or an isolation boundary
against that instantiator. The comparison uses only the physical/linear ports.

**Work.** Each of three page sizes has 32 direct-mapped rows with a full virtual
tag, physical frame and root epoch (2,304 bytes total). A hit takes at most three
tag probes and zero page-table reads, including another subpage of a huge leaf.
A cold successful walk fetches 4/3/2 entries respectively. Faults stop at the
first unusable entry and are not cached. `walkCount`, `translationHits`, and
`pageTableReads` are counts for this implementation, not the hardware TLB or
elapsed-time bounds. Colliding tags can cause repeated cold walks. Root changes
advance an epoch in O(1), clearing 96 tags only on the 64-bit wrap. Data writes
are visible on a hit. After editing page tables, reload the root before relying
on a changed mapping. There is no claim of INVLPG, SMP or shootdown support.

**Reproduce from the repository root** with Node, Make and an offline wasm32 C
compiler, e.g. `WASM_CC=/path/to/wasi-sdk/bin/clang` in the environment:

    make -C ricebox/sods check-machine-memory
    make -C ricebox/sods check-machine-kvm

The second command additionally needs Linux x86-64, a C compiler and accessible
`/dev/kvm` with support for the declared 1-GiB-page profile. It **fails** if the
hardware witness cannot run; it never substitutes a software result. The same
private physical RAM bytes seed both systems. KVM supplies its guest’s physical
address width. Linux KVM reports the translated GPA and a real vCPU executes
`MOV`, emits its data byte, then halts. Invalid reads instead run guest #GP/#PF
handlers; the witness reads the actual exception frame. A noncanonical address
is not accepted solely because a translation query returns a GPA. An unbacked
leaf must produce a KVM MMIO-read exit; no device response is supplied.

The memory rules are from the [Intel system programming manual, §4.5](https://cdrdv2-public.intel.com/922486/325384-092-sdm-vol-3abcd.pdf).
The independent runner uses the [Linux KVM API](https://docs.kernel.org/virt/kvm/api.html).
