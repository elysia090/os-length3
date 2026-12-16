# Checked finite read window

For a read-only straight-line x86 window, give each owned read a distinct
reply coordinate in the same transfer. Pull each address back to any
instruction entry through the preceding verified effects. A fixed list of
addresses is exact for all independent replies precisely when each pulled
address has zero coefficients on earlier replies. On a nonzero coefficient,
changing only that coordinate from zero to one changes the required
address. This rejects this representation, not the instruction or every
possible acceleration of the region.

The frontend currently admits quiet affine effects and flag-preserving
owner loads whose destination is a full or architecturally
zero-extended GPR. The narrow reply is zero-extended. It does not admit
a side effect, branch, or system effect in a read window. The verifieder
reconstructs the ordered marks, load widths and addresses from executable
bytes of the same ELF owner, and checks the submitted Wasm and matrices.
It stores pulled address rows for each admitted entry so that an interior
cut does not depend on an earlier execution or old reply.

At invocation, find the funded read-site range, ask the owner in order, and
apply a checked interval cut to the acquired replies. A denied funded read
uses one attempt and retires nothing. No later read is attempted and the
prefix includes only earlier retired effects. Zero budget acquires
nothing. The same decoded checked Wasm body applies each composed matrix
in the interval cover; there is no guest instruction replay. Relative
to the generic checked transfer, deriving all entry/read rows takes
O(n r d²) word work and O(n r d) stored words for n instructions, r read
sites and dimension d. At runtime the marks are found by binary search;
each acquired address has O(d) word work, plus its owner's actual lookup
and data read. Each interval kernel application has O(d²) work and the
interval cover uses at most O(log(n+1)) such applications. The full
four-instruction example below uses one application.

On the pinned ELF in [X86.md](X86.md), at the same live process owner,
three Qword loads at `0x416aa5..0x416ab4` obtain PHENT=56,
PHNUM=11, PHDR=`0x400040`, followed by the real TEST. The cut to
`0x416ab7` reads 24 owned bytes in three attempts and uses one checked
kernel. Bash has retired 535 instructions at this point; no shell output,
exit, or end-to-end performance is established. The result is from live
reads, not ELF header values substituted by the host.

`tests/read_window.rs` checks every test-window entry and cut, split
continuation, a middle denied read and an actual earlier-reply address
obstruction. `tests/compiler.rs` runs the corresponding unchanged checked
function body in V8. `proof/ReadWindow.lean` proves the reverse dependence
criterion and the abstract exact cut with a separately checked restore;
it does not prove the entire Rust x86/memory adapter.
