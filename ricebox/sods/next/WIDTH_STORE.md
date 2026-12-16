# Width-aware owner publication

The source decodes byte and wider immediate stores into the same scalar
store effect, using their actual widths and original effective addresses.
A one-byte store needs only one authorized byte. A legacy high-byte
register destination is not reinterpreted as a low byte.

The typed XMM bank can also supply two exact words to a single unaligned
16-byte store. The same checked affine frontier projects the original
effective address and both source words. The owner publishes the
contiguous little-endian bytes with its single whole-range write. It
publishes no store or next RIP before checking the exact destination
range and return profile. The XMM bank, GPRs and flags stay unchanged by
this store. Unsupported vector resource state is not an invented x86
exception.

If the destination is denied, the first exact denied byte determines the
memory event without knowing the data: one attempted instruction, zero
retired, no partial bytes. Opaque sources therefore still report that
event. On a writable range, different legal completions of an opaque
source word disagree on at least one published byte; the adapter cannot
substitute zero or authorize a successful cut without fixed source words.
Allocation limits are separate from permission and architectural effects.
Zero budget does not perform the write or select data.

The real pinned Bash performs the byte store at `0x513e7c`, then the
owner's second real Linux request at `0x513e96`, syscall 218. The
request spends one and retires zero at offer; its authenticated ack
spends zero, retires one, returns the configured virtual TID 1, and
registers clear-child-tid `0x5a4c50` without touching that address.
The subsequent actual guest store at `0x513ebe` publishes 16 bytes at
`0x5a4b28` with one checked affine body. The owner readback and
independent canaries agree, and the earlier FS setting survives.
The later pop and loaded return reach the actual caller at `0x4fada0`
after 50,317 used and retired. The caller's first Qword load is
already representable; this is an explicit continuation, not Bash
output or exit or a claim of further startup coverage.

Independent native tests cover unaligned and split-page success,
whole-page denial and a split into six writable plus ten protected
bytes. All native denied cases leave the backing canaries untouched
on the tested Linux host. Owner tests separately verify first denied
addresses, preserved CPU/bank/memory, and writable versus opaque cases.
V8 verifies 192 actual calls (3,648 output words) across the 16-byte
frontier and two byte forms. `proof/OwnerVectorStore.lean` proves exact
first denial, the two-sided demanded-byte determinacy criterion and
unchanged outside bytes in the abstract ordinary owner model. It does
not prove all hardware fault vectors or the full Rust and Wasm paths.
