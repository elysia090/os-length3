# Repeated whole-store effects and indirect control

This long-mode profile admits REP STOS with 1-, 2-, 4- or 8-byte
elements and the default 64-bit count/address semantics. The decoder
derives the width and register operands from the source meaning. Legacy
prefix order versus REX is explicit; not all duplicate or address-size
prefix forms are admitted. RFLAGS direction chooses ascending or
descending addressed elements. Debug, resume and alignment-flag
behavior outside the existing declared profile is not inferred.

A grant funds **one architectural instruction**, not a fake guest
retirement per store. Zero budget touches no data. A zero hardware count
retires once without querying the destination. Otherwise the owner
computes the first denied whole element through its permission extents,
without materializing a guest iteration. On a descending run it uses
the highest denied byte to find the failing element, then reports the
first denied byte *inside that element* in the normal order. The
existing pattern publisher commits just complete permitted elements in
one span. The same Wasm transfer projects exactly the corresponding
remaining RCX and RDI. A denied attempt leaves RIP on the repeat and
retires nothing, while preserving earlier whole stores and RDI/RCX
progress. A failure to reserve implementation capacity is distinct from
a guest protection outcome. Materializing real output bytes is still
work; no constant-time physical store claim.

The same frontier also now projects a long-mode near JMP target from
the live register or an owned qword. It does not fetch the target on the
same debit. A denied operand read precedes any target publication. Only
the declared lower canonical control range is admitted, and an
out-of-range target is not mislabeled as an architectural exception.
Long register PUSH/POP reuse the owned stack effect; for PUSH RSP the
published value is the old RSP, while POP RSP publishes the loaded
value, not an increment over it. MOVSXD register form reuses the
signed view rules, not a widened affine claim.

On pinned Bash, these effects execute the actual indirect startup
transfer and reach the libc frame at `0x4fac99` after 49,871 retires.
The real REP then publishes 38 qwords (304 bytes) with one checked
kernel and one architectural retirement. Existing indexed read-series
and weighted scatter subsequently reach `0x4facfd` after 50,051 total
retires. This is not process exit, first stdout, or a wall-clock
measurement. The scoped program prefix does not replace a whole process
driver or the head-only weighted record apertures.

Tests compare all direction/width cases against physical native
stores, and all selected boundaries against a whole-store reference
including partial progress and exact restart. The independent V8
harness exercises the unchanged emitted function bodies for repeated
progress, stack state and indirect target projection. The Lean proof
checks descending slot selection and the modulus-word final progress
for any effect count. It does not prove the Rust owner or the raw x86
decoder.
