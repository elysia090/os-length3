# W3 memory32 byte-window proof

Run here with Lean 4.27.0 (pinned by `lean-toolchain`):

```sh
lean -DwarningAsError=true -q Window.lean
```

Input is an unsigned memory32 base plus unsigned immediate, an access width
of 1, 2, 4 or 8 bytes, and an arbitrary RAM of aligned eight-byte beats. A
finite RAM of depth `d` exposes exactly `8*d` bytes. `sum33_exact` and
`admits_iff` justify the nonwrapping sum and whole-window bounds check.
`precise_oob` returns a trap with unchanged RAM and no port requests, even if
a crossing access would begin in range. Alignment hints do not restrict the
actual address.

`load_legal` proves little-endian reconstruction from one aligned read or
two consecutive aligned reads; `packed_lane` checks the exact bit positions.
`store_legal` proves correct little-endian
masked updates, and `store_preserves_outside` proves that every unselected
byte is unchanged. `all_beats_in_bounds` proves the listed physical requests
are in range. Load results are raw zero-filled bits; signed narrow loads
sign-extend from the selected width afterward.

`cross_needs_two_reads` gives indistinguishable single-read witnesses; an
unseen byte can change the correct result. `cross_needs_two_writes` shows an
arbitrary single aligned write fails for a crossing store with both beats
changed. Thus with one port per direction, a crossing operation requires two
request opportunities of that direction, not more physical ports. Without
lane enables, `rmw_refines_masked` specifies read–merge–full-write of the
partial beat; `partial_needs_old_lane` shows why the old data must be known.
Both halves of a crossing store are partial (`cross_has_disabled_lane`);
`unmaskedStore_exact` checks the resulting sequence. A beat's read and
replacement must not race with another write.

These are model proofs for an isolated access, not proofs of RTL equivalence,
read response latency, sign-extension circuitry, or scheduling throughput.
