# Checked typed vector words

The source defines a simultaneous relation over GPRs and the two
64-bit words of each XMM register. A destination word selects a GPR,
another entry XMM word, or an exact constant. The initial register-only
encoding scope includes the legacy `MOVQ` which writes low=GPR and
high=0, and the legacy `PUNPCKLQDQ` which writes low=old destination
low and high=old source low. Shared source/last-write evaluation
preserves the original operands when the registers alias. These
effects do not touch GPRs or flags. Vector arithmetic, vector memory
forms, MXCSR, upper AVX lanes and full architectural exceptions are
not in this scope.

The compiler puts both typed banks in the existing quiet expression
cover. The checked Wasm ABI has 48 inputs (GPR then XMM words) and 51
outputs (GPR, flag snapshot, XMM words). The verifieder certifies the
actual function bodies and derives their bank sources from the resulting
graphs. A hidden vector input can only escape as an exact direct XMM
copy in this profile, never into a scalar observer or arithmetic. An
unobserved input lane carries its entry origin; copying it
preserves the same symbol. Only scalar-known or literal lanes become
known without observing their prior values. The ABI's internal
placeholder is never published in place of an origin.

XMM availability is a caller-supplied resource of the same user owner,
not an advertised CPU feature, OS boot assumption or native fallback.
If unavailable, the cover selects the first funded required vector
instruction without charging it or crossing it. Earlier funded quiet
instructions still publish, and zero or a budget ending before the
vector instruction needs no bank. The kernel cost per paid interval
is its checked live term count and published word count, not a loop
or process speed measurement.

The pinned Bash's real bytes at `0x513e71` and `0x513e76` execute on
an explicitly available bank with no guessed entry values. Both XMM0
words become `0x5a4b18`, all thirty other origins survive, and the two
retirements use one checked body with 47 live terms. The same owner
then follows the JNE using the preceding TEST flags to the unsupported
byte-store frontier at `0x513e7c`, with 50,302 used and retired. No Bash
output or exit is claimed.

The native oracle compares 180 positive intervals with exact signed
bit patterns, register and flag preservation, and all start/cut
possibilities of the two actual instructions. An independent V8
harness compares all 51 words across 192 runs over the three checked
functions. Authority/knownness tests exercise zero and split grants,
unavailable bank detection, and the same owner before and after a
pending Linux request. `proof/TypedBank.lean` proves simultaneous
composition, concretization of origin symbols, the exact knownness
criterion and the abstract unavailable-bank boundary. The full Rust,
Wasm and raw x86 implementation are not Lean-proved.
