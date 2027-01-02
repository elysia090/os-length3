# Mathematical derivation

Start with a single guest step. A budget funds a prefix of those steps.
An optimization must give the same state, stop reason, charge, retirement
count and ordered outputs at **every** budget. For a repeated transformation
the only ranks that need further inspection are those where an observation
might change.

| Question | Entry point |
|---|---|
| Which programs and costs does the model cover? | [Theorem guide](#mechanically-checked-lemmas) |
| How does one loop become a matrix? | [Observation families](#affine-observation-families) |
| What runs in the product? | [Fixed-width execution](#fixed-width-execution) |
| What can we still skip when a first event is unknown? | [Quiet prefixes](#proving-and-reusing-quiet-prefixes) |
| How does the root solver pay for the search? | [Tree cost](#cost-across-the-tree) |

## When a repeated transition gives a Newton polynomial

Let \(A\) be a linear transformation of word-state vectors, with a final homogeneous coordinate for affine updates, and let \(h\) be the row tested for zero. A degree-at-most-\(d\) Newton expression for \(hA^kx\) works for every entry state \(x\) exactly when
\[
h(A-I)^{d+1}=0
\]
as a row in the word ring. For affine states, equality on the zero entry and each entry basis vector determines the homogeneous row. The coefficients at a particular entry are \(a_j=h(A-I)^jx\). Sufficiency follows by expanding \(A^k=(I+(A-I))^k\) and cancelling all higher powers in the observed row. Necessity follows by taking the \((d+1)\)-st forward difference at zero on every entry state. This condition does not test coefficient parity. Parity is used later to choose the arithmetic reduction and to rule out root classes.

If the observation is sampled on a fixed stride \(p\), the same statement applies within each residue \(e\): its transfer is \(A^p\), its row is \(hA^e\), and its ranks in the original order are \(e+pk\). Because powers of \(A\) commute, the single row condition \(h(A^p-I)^{d+1}=0\) is equivalent to the condition on every residue (one of the residues is zero). Compare the least paid ranks from the residues in that original order. This is a criterion for this finite-difference representation, not a lower bound on algorithms outside it.

## Affine observation families

Let \(R=\mathbb Z/2^w\mathbb Z\) with \(w\ge1\). Let \(A\) act on columns of dimension \(n\ge1\), including the constant coordinate if the update is affine. Let \(S\) be the \(A\)-invariant \(R\)-module spanned by the iterates of all allowed entry states under the lap map. In particular, \(S\) is the closure under the lap map, not just the set of entry states or the states of traces truncated at their first exit. A guard inside a lap is pulled back to its start: use \(h=h_{\rm raw}P_{\rm pos}\), where \(P_{\rm pos}\) is the prefix transformation up to that guard. A comparison with a constant is included by subtracting that constant on the homogeneous coordinate.

### Membership is an exact row-power test

Write \(D=A-I\) and \(W=\langle hA^j|_S:j\ge0\rangle_R\). By Cayley–Hamilton the first \(n\) rows generate \(W\), so \(m=\dim_{\mathbb F_2}(W/2W)\le n\). Right multiplication by \(A\) and \(D\) is well-defined on \(W\) by invariance of \(S\). The following are equivalent:

1. Some positive finite difference vanishes uniformly: \(hD^r|_S=0\) for some \(r\ge1\).
2. \(D\) acts nilpotently on \(W/2W\).
3. \(hD^{nw}|_S=0\).
4. For \(p=2^{\lceil\log_2 n\rceil}\), \(h(A^p-I)^w|_S=0\).

Indeed, the first condition implies the same vanishing on all of \(W\), by commutation. Nilpotence on the quotient implies \(WD^m\subseteq2W\) for \(m\ge1\); iterating gives \(WD^{mw}=0\). In characteristic two \(A^p-I=D^p\) on the quotient, so \(W(A^p-I)\subseteq2W\). Conversely, vanishing of \(h(A^p-I)^w\) implies vanishing on \(W\) and hence nilpotence of \(D\) on the quotient because \(p\) is a power of two. If \(W=0\), the observation vanishes and no stride search is needed. The stride bound can use \(m\) in place of \(n\) when \(m\) is known.

Compute \(D^{nw}\) by repeated squaring and test the row on generators of \(S\). The dense cost is \(O(n^3\log(nw+1))\) word operations when those generators are supplied as a list of at most \(n\) elements. One power is shared by all guards for the same \(A,S\). After membership is known it is optional to try smaller dyadic strides to reduce the number of phases. Acceptance is monotone in the doubling of a stride, since \(A^{2s}-I=(A^s-I)(A^s+I)\) and the factors commute. No test on the parity of the live entry state is required. Failure establishes nonmembership in this representation only, not a lower bound on any other execution algorithm.

### First nonzero, first zero, and the paid boundary

By Cayley–Hamilton, an observation \(y_k=hA^ks\) obeys a recurrence of order at most \(n\) over \(R\). Its first \(n\) consecutive values cannot all vanish unless the rest vanish. To find the first nonzero in a paid window, start at that window's initial state and inspect at most the first \(n\) paid values. This does not require finite-difference membership. The statement also holds over a smaller word ring for a comparison testing only low bits.

For a first-zero guard in the admitted family, split ranks into residues \(k=e+pj\). The Newton coefficient of order \(i\) on a phase is \(hA^e(A^p-I)^is\); the degree is at most \(w-1\). Intersect each phase with the paid window before taking its least root. Across phases and guards, choose the least pair \((k,\mathrm{pos})\) in execution order. A prior taken exit would supply a smaller pair, contradicting minimality. Restore the state at the selected position using \(A^ks\) and its prefix transformation. These steps apply to an exact lap model whose only omitted effects are unobservable inside the paid window; mandatory external observations and outputs are charged separately.

### One more doubling makes the effective degree small

Choose \(p\) such that \(WB\subseteq2W\) for \(B=A^p-I\), as guaranteed by the power-of-two bound above. Put \(C=A^{2p}-I=2B+B^2\). Then \(WC\subseteq4W\); all phases at stride \(2p\) have Newton degree at most \(\lceil w/2\rceil-1\). At \(w=64\) this is 31, with denominator-cleared precision at most \(64+v_2(31!)=90\) bits. The inclusion \(WB\subseteq2W\) is stronger than the condition \(hB^w|_S=0\) used to try a smaller stride for the ordinary solver. For example, take \(A=I+J\), where \(J\) is the \(3\times3\) nilpotent upper Jordan shift, \(h=(1,0,0)\), and \(w=3\). Stride one passes because \(J^3=0\). However, \((A^2-I)^2=4J^2\ne0\pmod8\), so doubling stride one does not provide the halved-degree bound. Use a certified stride with the stronger inclusion for the factor-lift path.

Fix one phase. Choose \(m\) module generators and a matrix of integer lifts \(L\) representing \(C/4\) on their generators: action by \(C\) on a generator is four times the corresponding linear combination. No freeness of \(W\) is assumed. If \(\tilde b_i\) is the integer scalar sequence given by the phase coordinates, \(L^i\), and the entry evaluations, then \(a_i\equiv4^i\tilde b_i\pmod{2^w}\). The sequence \(\tilde b_i\) obeys an integer recurrence of order \(m\). Thus \(v=\min_{i<m}v_2(\tilde b_i)\) is a lower bound for all its valuations. The identically zero case is immediate. Let \(j_0<m\) attain this minimum.

If \(2j_0+v\ge w\), all \(a_i\) with \(i\ge m\) vanish. Otherwise the valuation of a nonzero representative of \(a_{j_0}/j_0!\) is \(v+j_0+s_2(j_0)\), where \(s_2\) counts set bits. For \(i\ge m\), any nonzero coefficient has valuation at least \(v+i+s_2(i)\). Here \(s_2(j_0)\le\lfloor\log_2m\rfloor\) and \(s_2(i)\ge1\). It follows that for
\[
i\ge m-1+\lfloor\log_2m\rfloor,\qquad i\ge m,
\]
the coefficient valuation strictly exceeds that of the witness \(j_0\). Clearing denominators adds the same valuation to all terms in the falling-factorial basis. Its change of basis to monomials is unitriangular, so removing the common power of two and reducing modulo 2 gives degree
\[
u\le m-2+\lfloor\log_2m\rfloor\quad(m\ge2).
\]
For \(m=1\) the primitive reduction is constant, or the observation is identically zero. The estimate bounds the degree of the reduction, not the degree at full precision.

A scalar example is \(f(k)=3^k-1\) for \(w\ge2\). At stride one the coefficients are \(a_0=0\) and \(a_i=2^i\) for \(1\le i<w\). After denominator clearance the minimum coefficient valuation occurs exactly at the powers of two, so the primitive reduction has degree \(2^{\lfloor\log_2(w-1)\rfloor}\). This is a witness about the coefficient sequence (or the ambient diagonal action on \(R^2\)), not about the smaller orbit module \(W\) at stride one: for \(h=(1,-1)\) and \(A=\operatorname{diag}(3,1)\), evaluations of \(W\) at \((1,1)\) are even but \(h(A-I)(1,1)^\mathsf{T}=2\), which is not an evaluation of \(2W\). The sequence \(5^k-1\) illustrates stronger coefficient divisibility at stride one, not a claim about the corresponding minimal orbit module.

### A bound before doubling for the cyclic observation module

For the specific module \(W=\langle hA^j|_S:j\ge0\rangle_R\), the stronger inclusion \(W(A^p-I)\subseteq2W\) already yields a bound on the effective degree that is independent of \(w\). Here \(p\) is dyadic and need not be the largest stride, but the inclusion must hold. More generally one can assume separately that \(A\) is unipotent on \(W/2W\). The bound is \(u<m\lfloor\log_2 m\rfloor\) if \(m\ge2\), and \(u=0\) if \(m=1\) and the observation is nonzero.

Indeed, \(h(A^p-I)=2hL(A)\) on \(S\) for some \(L\in R[X]\), by cyclic generation. Commutation extends this identity to all of \(W\). Choose \(m\) generators lifting a basis of \(W/2W\), and let the integer matrix \(A_{\mathbb Z}\) represent the lift of \(A\) on these generators. The action of \(A\) modulo 2 is unipotent, and \(C=L(A_{\mathbb Z})\) modulo 2 is a scalar \(cI\), \(c\in\{0,1\}\), plus a nilpotent matrix. Put \(F=C-cI\). Its characteristic polynomial is \(X^m\) modulo 2, so Cayley–Hamilton over the integers gives \(F^m=2E(F)\) for an integer polynomial \(E\).

For one phase and one entry, write \(a_i\equiv 2^i\beta_i\pmod{2^w}\), with \(\beta_i=\lambda C^i y\), and put \(\gamma_i=\lambda F^i y\). The row \(\lambda\) describes the phase in the generators, and \(y\) lists their evaluations at the entry. For \(v=\min_{j<m}v_2(\gamma_j)\), the recurrence gives \(v_2(\gamma_i)\ge v+\lfloor i/m\rfloor\) by factoring powers of \(F^m\). The all-zero case is immediate.

If \(c=0\), \(\beta=\gamma\). If \(c=1\), expand \(\beta_i=\sum_{j\le i}\binom ij\gamma_j\). In the weighted valuation relevant to denominator clearance, a nonzero contribution with \(j<i\) has weight
\[
v_2(\gamma_j)+v_2\binom ij+s_2(i)
=v_2(\gamma_j)+s_2(j)+s_2(i-j)
>v_2(\gamma_j)+s_2(j).
\]
The minimum weight and its attaining indices are therefore preserved under this triangular transform: an off-diagonal term cannot attain the global minimum; a diagonal minimum cannot cancel. This remains valid modulo \(2^w\): if \(2^j\gamma_j\) has been truncated to zero, its contribution to \(2^i\beta_i\) is a multiple of \(2^w\). Equivalently, if a surviving index \(i\) has weighted valuation \(g_i\), no strictly smaller score \(g_j\) at \(j\le i\) could have disappeared through truncation, because \(g_j+v_2(j!)\le g_i+v_2(i!)<w\).

Let \(j_0<m\) attain \(v\). If \(j_0+v\ge w\), every index \(i\ge j_0\) vanishes on the \(\gamma\) side and the effective degree is at most \(m-2\) when nonzero. Otherwise its weight is at most \(v+\lfloor\log_2m\rfloor\), and for \(i\ge m\lfloor\log_2m\rfloor\) with \(i\ge1\), the bound on \(v_2(\gamma_i)\) and \(s_2(i)\ge1\) make the weight strictly larger. For \(m=1\) the surviving witness is \(j_0=0\); every positive index has strictly greater weight.

Thus the general factor lift also works at the undoubled certified stride with \(q=O(m\log(m+1))\). Doubling trades twice as many phases for a smaller effective-degree bound \(q=O(m)\) and roughly half the full Newton degree. For fixed \(m\) both choices give the same asymptotic class in the word width. A wall-clock choice between them is not implied.

### General factor lifting with a delayed inverse

Let \(Q_k\) be the monic degree-\(q\) factor selected by the two root multiplicities modulo 2 and lifted so far modulo \(2^k\). If \(q=0\), the primitive polynomial has no roots and no lift is needed. The multiplicities at 0 and 1 can be found by Taylor Horner sweeps with doubled truncation limits; the \(O(d(q+1))\) preparation cost is included below. Advance to precision \(k+\sigma\), with \(\sigma=k\) except for a possibly shorter final round. At precision \(k+\sigma\):

1. For \(P(X)=\sum_{j=0}^d c_j(X)_j\), compute \(T_k=P\bmod Q_k^2\) by descending Horner: begin at \(c_d\), then replace the accumulator by \((X-j)\,\mathrm{acc}+c_j\) for \(j=d-1,\ldots,0\), reducing each time modulo the monic \(Q_k^2\). This is the only sweep of the high-degree input, costing \(O(dq)\) operations with \(O(q)\) working storage besides the input.
2. Divide \(T_k\) by \(Q_k\) to get \(T_k=Q_k\widetilde U_k+R_k\) with both degrees below \(q\). Then \(R_k=P\bmod Q_k\) and \(\widetilde U_k\) is the remainder of the full quotient modulo \(Q_k\). This smaller division costs \(O(q^2)\).
3. Keep an inverse \(V\) from the previous round, valid to \(k_{\rm valid}\) bits under its quotient and modulus. Both are unchanged at that precision by the previous correction, so the seed remains valid after reduction by the current \(Q_k\). If \(\sigma>k_{\rm valid}\), update once to precision \(\sigma\) by \(V\gets V(2-\widetilde U_kV)\). The error is squared. The invariant \(k_{\rm valid}\le k\le2k_{\rm valid}\), initially \(k=k_{\rm valid}=1\), guarantees the required precision. A nonfinal round leaves \(V\) valid to \(\sigma=k\) for the next round. The final round omits the update entirely when \(\sigma\le k_{\rm valid}\).
4. Set \(\Delta Q=(R_k/2^k)V\bmod (Q_k,2^\sigma)\) and \(Q_{k+\sigma}=Q_k+2^k\Delta Q\). This cancels the remainder modulo \(2^{k+\sigma}\), since \(2^{2k}\) vanishes at that precision. The leading coefficient stays monic. The quotient stays odd at every integer, so none of the integer roots change.

The smaller inverse and correction operations each cost \(O(q^2)\). The round does not invert in the new quotient at the end, which would require another high-degree sweep or extra information about the full quotient. With \(q\le u\), fixed \(n\) and guard count, \(d=O(w)\), and precision \(O(w)\), the general factor lift costs \(O(w\log(w+1))\) wide-word operations. At geometrically increasing precisions it costs \(O(w\,\mathsf M(w))\) bit operations, provided \(\mathsf M(b)/b\) is nondecreasing and operands are restricted to the current precision. The completed round precisions have sum less than three times the final precision: the exact doublings before the last round sum to less than twice its starting precision, and the final precision is charged once. The fixed-degree root solve adds \(O(\log(w+1))\) wide-word operations; state reconstruction adds \(O(1+\log(N+1))\) wide-word operations where \(N\) is the number of skipped laps. [The coset engine](src/solver/coset.rs) implements the fixed 64-bit case by parity splitting and Newton lifting.

### Fixed-width execution

Every [checked register loop](src/solver/polynomial.rs) has one tape.
Each lap has a transition and its own list of observations. Exact repetitions share the
decoder witness and PC map. A run may be cut at any instruction.
[Verification](src/solver/cut.rs) compares each run to its encoding
and checks every executable source page before it grants authority.

[Symbolic execution](src/solver/polynomial/symbols.rs) records each
condition at its actual position within the lap. A register with no writes
in the selected lap acts as a scalar. If the lap only copies, adds,
subtracts or compares it, it is an identity coordinate and the equations
hold for all its values. Otherwise its value is part of them: on each
arrival the model checks those inputs and rebuilds if they changed.
A shift to the left by a constant is a multiplication by a power of two. Failed reconstruction
permits only the real witnessed steps. No cached answer depends on
unexamined register values.

A lap is a path in one address-ordered tape. Its successor after a
branch is either the next selected instruction or the head. A conditional
branch contributes the predicate for leaving that path. An unconditional
edge must agree with its successor. In a second arm the omitted address
interval contributes neither a transition nor a paid position. A change
of arm rebinds every read-only parameter before any more skipping. In
particular, the two subtractions in Euclid's algorithm use different
invariant operands. The cost bound applies per silent interval.

The [basis](src/solver/polynomial/forms.rs) starts with the registers
to restore and the monomials used by the observations. For each coordinate
M, substitute the lap updates into M and add the missing monomials.
At closure each substituted expression is a row of a matrix A. By induction
the vector of coordinate values after j silent laps is A^j x. Products of
any represented degree obey the same identity. Closure is resource bounded.
The current limits are 128 decoded runs, 160 monomials, exponents fitting
in u8 and at most 160 terms in a stored form or intermediate product.

A 32-bit calculation keeps the low 32 bits of the corresponding word.
Shifting operands left by 32 embeds equality and order into 64-bit tests.
If a later instruction needs a zero-extended result at full width, the
upper bound 2^32 - 1 becomes an observation before that use. A failed bound
ends skipping. The CPU executes the affected lap with its true width.
Writes are masked on restoration, including a 32-bit identity.

More generally let `M = 2^q − 1` be an invariant AND operand with
`0 < q < w`. Addition and subtraction commute with reduction modulo
\(2^q\). Retain the full affine expression and project only at observations
and restoration. Admission requires the last write to clear the high bits.
A use outside that coordinate, a test of the unmasked intermediate or a
change to the mask invalidates this argument. For a comparison with
\(c\in[0,M]\), left shift both residues by \(64-q\) and use unsigned
order. The original operands were nonnegative even for signed comparisons.
For a constant outside this interval, replacing the residue by zero
preserves equality and both orders against the original width-aligned
constant. Sign-only guards on projected tapes are excluded. Every partial
lap still executes the real flag producers.

For a row g, [the orbit](src/solver/polynomial/orbit.rs) looks
once, when the lap is admitted, for a transient t, a period s <= 8 and a
degree d <= 32 with g A^t (A^s - I)^d = 0. Transients 0, 1, 64 and 64m
are tried: the nilpotent part of A modulo 2 dies within m laps, and every
power of two within 64 times as many. The rows g (A^s - I)^i, i < d, are
then Newton coefficients for every residue class r < s after t laps:
g A^(t+r+js) x = sum_i C(j, i) g (A^s - I)^i A^(t+r) x. The first t laps
are read directly. A nonzero test needs no certificate: m zero words in
a row stay zero forever by Cayley-Hamilton, so at most m words are read.
A guard with no certificate is read lap by lap up to the earliest exact
answer of the other guards. A scheduler hint never reads.

Equality uses at most 32 Newton coefficients. Multiplying by d! gives an
integer polynomial P in the power basis whose zeros modulo
2^(64 + v2(d!)) (at most 90 bits) are exactly the funded zeros.
[The coset engine](src/solver/coset.rs) splits on
the parity of a root, lifts a simple root by Newton doubling and divides
out the content after each substitution X -> a + 2X. Each leaf is a
coset base + 2^bits Z, and the first funded rank is the least element at
or after the window start. No rank is scanned.
Affine order uses two coefficients per operand and [floor sums](src/solver/order_clock.rs).
A [proved join](src/solver/polynomial/paid_weights.rs) contributes a
cost correction and a commuting register displacement. Its price for n
laps is L*n - gap*hits(n). With no such join the gap is zero. The same
prefix selection and state reconstruction apply in both cases.

The [same executor](src/exec/checked_cut.rs) handles the
ordinary and checked tapes. A grouped operation uses its last real operands
to produce the flags. An [independent bit update](src/solver/polynomial/independent.rs)
has the form `(x & keep) XOR flip`. Overwritten bits stabilize in one step
and toggled bits cancel in pairs. A carry chain can advance independently
only when no other operation writes CF and its source is invariant or the
destination itself. Admission checks disjointness against all other operands.

For budget B select the greatest q with C(q) ≤ B, where C is the
strictly increasing price. Then r = B − C(q) is smaller than the
actual next lap. A verified join has only the terminal observation
left. If that observation fires on lap j, its price including the
branch is C(j+1), even when this last arm is short. For a prefix
that passes the fork on a short arm, add the omitted length to its
ordinal. At the fork itself the real branch determines the successor.
The [Lean checks](test/proof.lean) prove the rank and ordinal arithmetic
in `paid_residue` and `arm_ordinal`.

The contiguous paths store register definitions in ordinal order.
At a cut, predecessor search selects the input of each final writer.
A polynomial definition stores its expression and output width. For
an isolated bitwise coordinate, compose the mask and XOR constant as
each producer is admitted. For a projected sum, the last AND discards
all but q bits. Every preceding addition or subtraction has width
greater than q, so all biases before this AND combine modulo 2^q.
Afterwards the last Dword write, if any, reduces the next sum modulo
2^32, including all previous truncations since that AND. The final
Qword additions form a single bias. These three stages reconstruct
even an intermediate unmasked value at every cut.

CF, OF and ZF identify all distinct status producers in this vocabulary.
Evaluate their last preceding writers in ordinal order, restoring each
writer's operands from the same lap input. A product writes CF and OF.
INC and DEC preserve CF. All other arithmetic status bits follow the
last ZF writer. For an isolated ADC or SBB, admission excludes any
other CF writer and any other user of its destination. If the cut passes
it, this operation necessarily occurs among the selected writers.
It consumes the original CF and leaves its result live through later
restorations. At its own cut, apply only its funded repetitions.

Finally apply the selected run up to the paid position. An entire final
lap or a prefix needs at most four run evaluations, including at the end
of an omitted arm. For S runs at fixed symbolic size the index uses
O(S) space and O(log(S+1)) work per reconstructed endpoint. A
noncontiguous alternative may still require the ordinary suffix. An
interior start uses incoming flags until the first verified head.
An actual early departure or an unfunded instruction ends the interval.

The scheduler may query the same interval on a private state before a grant.
It may probe the first unproved boundary of each disjoint interval.
A query still requiring a sequential walk returns no offer. Reusing the
whole offer requires the same verified plan, head registers and exact
remaining budget. A grant still
requires live page subscriptions and exact bytes. The matrix cache stores
squares of A, growing its length geometrically up to 32 matrices for a u32
grant, plus two composed powers keyed by exact rank. A new square costs
O(m³), applying a square costs O(m²), and a repeated rank can use one
matrix-vector product after composition. Power storage for the largest
distance N requested so far is O(m² log(N+1)) words for N positive.

With fixed width, dimension, guard count and stride limits, a certified
interval costs O(1 + log(N+1)) arithmetic operations for N skipped laps.
Uncertified observations share an exact walk over the union of the
remaining windows. It stops at the earliest event, a proved cycle or
the funded end. Costs add across changes of branch or precision.
Repeated width boundaries may require actual execution each lap.
Preparation, source authorization, grants and external effects have their
own costs. Rust uses a u32 budget. The growing-width analysis concerns
the general algorithm. The Lean comparisons test the root solver and
do not constitute a refinement proof of Rust or Wasm.

### Following observed control flow

An instruction has a PC, a decoded rule and a handle to its executable
dependencies. [Following an edge](src/jit/region.rs) requires that
the actual next PC equals the target PC, the handle is still live and
the target belongs to the current mapping epoch. Changing the decode mode discards
all windows. Switching windows keeps observations of each address range
separate. Entry dispatch has priority at a protected start. The successor
of a branch depends only on the real CPU.

Induct on the funded prefix. The first instruction uses ordinary
dispatch. After each step the committed state, remaining budget and
next PC determine whether another step is allowed. A live edge supplies
the same rule as an ordinary placement hit. Both use the same operand
checks, effect, fault path and retirement. System instructions, strings
and host calls leave this traversal. Its grant ends at the next device
deadline. A failed edge spends no work and returns to dispatch at that PC.

Each node holds at most two direct edges. Selecting a successor and
checking its handle and epoch take constant work. The instruction,
entry checks and memory accesses keep their own costs. A data-dependent
walk of \(N\) instructions can still require \(\Theta(N)\) steps.

### Materializing a generated prefix

The [general emitter](src/jit/mod.rs) keeps the original index
of every operation. A label can change its placement, but the effect
callback and any cursor still name that index. Every incoming branch,
nonadjacent continuation or external entry starts a block. An internal
transfer predicted from repeated observations compares its actual target
before continuing. The number of other pending edges in the construction
queue cannot affect this comparison.

An independently callable block starts at a label with no live local
state from its predecessor. Its incoming state consists of the actual PC,
registers, flags, memory and remaining grant. The original base supplies
the displacement origin. The owner resolves a selector through the live
binding, checks its operation PC and validates the whole permission cover.
A new binding with a different layout can use a stale selector only when
that selector still names the exact PC in its own table. All incoming
scalar links to published starts are cut. The cursor, invariant-read and
closed-kernel contracts keep their own entry requirements.

For a chain of \(q\) separately callable suffixes of a common sequence
of \(n\) instructions, independent emission can copy
\(n+(n-1)+\cdots+(n-q+1)\) operations. If all those heads belong to one
live observed plan, the emitter writes \(n\) operations and at most \(n\)
selectors. A suffix call uses an indexed lookup and the original binding.
No plan is built for that suffix. This bound excludes overlapping plans
with different entry requirements and re-emission after invalidation.

The [observed walk](src/jit/region.rs) stops at an already callable
successor, including a block inside another plan. It records a handoff.
If \(q\) fresh prefixes of lengths \(p_i\) reach one live, callable
suffix of length \(s\), they need \(\sum_i p_i\) new operations and
\(q\) outgoing edges. Copying that suffix into each prefix would add
\(qs\) operations. This saving lasts only while the suffix is usable.
The planning check grants no permission to execute it later.

An open walk may encounter an observed branch whose target belongs to
an old mapping. When discovering a start on another grant, a failed
permission probe leaves an external edge with that same PC. If the CPU
takes this arm, dispatch fetches the destination in the current mapping.
The remaining plan still passes the full permission check before emission,
at publication and on renewal. With at most two outgoing edges per start
and at most 15 source bytes per instruction, the walk still takes linear
work in the reached subgraph plus the cost of permission probes.

Within a device grant, induct on successful
[transfers](src/jit/frame.rs). Before each transfer, the CPU
holds the committed registers, flags and actual destination. The caller
has paid exactly the prefix removed from the remaining grant. The next
binding receives that remainder and the predecessor's last paid PC. If
it completes zero instructions, the predecessor still supplies the last
paid edge. A fault, a failed read guard or an exhausted grant cannot
initiate a transfer. Linked execution and protected starts keep their
owner checks.

The [owner](src/exec/blocks/mod.rs) lends its active and
parked windows for the duration of the call. A cached transfer requires
the full PC and a ticket covering code publication and both executable
epochs. A miss resolves the actual binding and checks its permissions.
Only absence can be cached as a missing destination. A mapping change
requires a fresh ticket. An entry in a parked window cannot supply a
cursor in the active window.

If the grant began with IF set, its end already respects the device
deadline or the end of an interrupt shadow. Clearing IF can only remove
an interrupt opportunity. Restoring IF in that same grant keeps the
original bound. A grant begun with IF clear must return on enabling
interrupts so the owner can establish the first deadline. A change to
tracing, resume or alignment policy always ends the grant.

A selector check reads its operand at the current privilege before the
owner reads the descriptor. Both executors use the same descriptor and
flag rules. A syscall return validates the privilege, mode and canonical
target before committing the selectors or flags. Success publishes the
new PC and ends the grant even if the interrupt flags are unchanged.

Across \(r\) transfers in \(b\) generated chains, the graph sees at
most \(b\) final edges. There are still \(O(r)\) slot probes. Each hit
costs constant work. Collisions, publication and invalidation can force
up to \(r\) slow lookups, with dependency validation charged separately.

Let \(L(v)\) be the number of operations in block \(v\). For independently
callable labels, define the forward cost by
\[
H(v)=L(v)+\max(\{0\}\cup\{H(w)\mid v\to w,\ \mathrm{rank}(w)>\mathrm{rank}(v)\}).
\]
Reverse layout order computes these bounds in one pass. By induction,
every path from \(v\) to an exit or a non-forward edge uses at most
\(H(v)\) operations. Comparing a fresh grant with \(\max_v H(v)\) covers
all possible external entries. Write \(H=\max_v H(v)\). With \(g\) units
available, one reservation pays for \(t=\lfloor g/H\rfloor\) consecutive
forward paths. Their lengths may all differ. The first return may even
be to a different head from the starting one. Each path costs at most
\(H\), so the sum of their costs is bounded by \(tH\le g\). A nested
return ends a path and can start the next one within that reservation.
When the reservation runs out, compare the exact balance with the
length bound at the actual destination. If that bound fits while
\(g<H\), reserve just that one path. This exception depends on the
destination alone. The next return always renews the reservation.

Choose a reference length \(d\) from the first closing span in layout.
The choice affects emitted code size and has no semantic precondition.
For balance \(g\) at layout offset \(p\), the generated local is
\(R=g+p-td\pmod {2^{32}}\). Consecutive instructions leave it unchanged.
A forward skip from \(p\) to \(q\) adds \(q-p\). On a return use
\[
 R'=R+d+q-p,\qquad t'=t-1,\qquad
 R'+t'd-q=R+td-p\pmod {2^{32}}.
\]
When the return span equals \(d\), only the count changes. A generated
exit removes the layout position and adds back the unused spans at one
shared exit. A successful transfer with remaining credit \(g'\)
keeps \(k=\min(t,1+\lfloor g'/H\rfloor)\) paths including the current
one. Since \((k-1)H\le g'\), the actual successor can spend its own
path even if the last transfer took the forward branch. This count is
maximal under both bounds by `reserve_keep`. On exhaustion publish
the exact cut and zero the count. A refusal leaves both locals intact.
Without batching, take \(t=0\). The [Lean checks](test/proof.lean)
`reserve_paths`, `reserve_return` and `reserve_reset` verify the sum
bound and both wrapped identities. They do not formalize Wasm emission.

Constructing these bounds and finding the reference span takes
\(O(V+E)\) work and \(O(V)\) space for \(V\) blocks and \(E\) edges.
One reservation uses one extra i32 local. A sequence of full reservations
with sizes \(t_i\) uses one division per reservation, one per
successful continuing transfer and at most \(\sum_i t_i\) return updates. Only a separately proved value or memory
summary can eliminate work inside the traversals. In particular the
worst case for a data-dependent loop is still linear in the input read.

The ordinary generated edge uses the same weighted prefix as a checked
register entry for a contiguous closed tape. Write $L$ for
the long arm length and $d$ for the saving on the short arm. If $S(k)$
counts the short choices among the first $k$ laps, then
$C(k)=Lk-dS(k)$ has increments in $\{L-d,L\}$ with $L>d$.
For the recovered budget $g$, search for the largest $k$ with $C(k)\le g$
between $\lfloor g/L\rfloor$ and $\lfloor g/(L-d)\rfloor$.
This costs $O(\log(1+g))$ price queries. Counting choices and advancing
the register orbit have their own costs. An earlier observable exit
limits this prefix before any state is committed.

Materialize the last full lap from rank $k-1$ when $k>0$. Apply the
funded remainder at rank $k$ using that rank's actual arm. The last
writer supplies each status bit and the final funded instruction
supplies its own PC and its successor. Without a complete output map
the generated edge declines the summary. Grouping observed transfers
alone removes inter-module dispatch inside the graph and gives no
sublinear bound on guest memory effects. These are implementation
conditions checked by the execution tests, outside the Lean model.

Every unsigned budget test uses this recovered value. A timestamp sees
the value after its own debit. A fault at offset \(k\) exposes exactly
\(k\) completed instructions of this block. A revoking store includes the
store itself. A first-operation fault needs the incoming last PC, which
the predecessor retains on such edges. For a nonempty prefix the last PC
is known statically. The owner separately charges a failed attempt.

Suppose the return goes to an earlier label containing one
nonfaulting operation that preserves status and falls directly into
the current loop body. After funding that label, emitting its operation
on the returning edge reaches exactly the same state as going through
the selector. Both locations use the original operation and instruction
address. The paid position advances by one with no change to the local.
If the first operation of the body can expose its predecessor, it now
sees the header PC. A short renewal exits before the copied operation.
An independent arrival at either original label retains its own state.
The code growth is bounded by one operation per such edge.

At an unfunded entry the selector identifies the first unpaid operation,
also when credit is zero. The owner follows actual branches on the same
validated operations until the first exit, changed authority, boundary
or exhaustion. No earlier operation runs again. A standalone export
retains individual cuts. Unlabelled bindings keep block-local funding.

Flag demand propagates backwards through paid forward edges by union.
An observable exit, possible fault or owner effect requires all relevant
bits. An unconditional write kills only its own bits. Induction on the
remaining forward path proves a dropped bit is overwritten before any
observation. A non-forward edge can use the same reasoning only after
checking that the next traversal is funded. Otherwise it publishes the
flags needed by the short continuation.

For a bound region, a [deferred status](src/jit/deferred.rs)
consists of an operation class, width, both inputs and the result.
An empty tag means that the ordinary live flag bits already suffice.
Otherwise interpreting the tag with the existing arithmetic emitter
reconstructs the most recent full definition. Only addition, subtraction
and logical results are needed, at four widths each. NEG is subtraction
from zero. The recipe for TEST also covers AND, OR and XOR.
A shift by a nonzero constant is one more class, for SHL, SHR and SAR.
Intel leaves AF, and OF for a count above one, undefined. If the old bits
were kept there, a shift would read the status before it, and no recipe
could replace that. The hardware we compared with leaves AF clear and an
OF that depends on the operand alone, for every width and count. So the
status is a function of operand and count, a full overwrite, and earlier
producers are dead before it. A count in CL can be zero and then keeps
the status; it stays outside.

Each outgoing edge must lead to a full overwrite before any use of
the old flags or reuse of their saved inputs, or to the common exit.
An adjacent condition may consume the saved ALU inputs or result
directly. The compiler checks both successors. An unresolved cycle
of transparent blocks keeps ordinary status evaluation. A failed
operand leaves the incoming tag intact. A successful full definition
clears or replaces it. Moves through memory preserve the tag, even
on a committed store that stops the grant. A short grant, fault or
transfer materializes the tag before writing the CPU state. Thus
induction over the completed prefix includes exits before an overwrite.
The recipe list holds one element per class and width in use, so its
length does not depend on the size of the region.

A self-edge within a scheduled block branches to its own Wasm loop
header. Other entries retain the original selector. The self-edge
checks the next grant before taking the branch. The local branch removes
the shared dispatch without changing the number of paid visits.

A [page permission](src/ownership.md#committed-word-translations)
belongs to the memory owner. Index a bank by the low eight bits of
the virtual page number and verify the whole unsigned byte range.
A zero pointer bias is valid. The empty tag names a page which would
select a different slot. Physical banks never move. Mapping and privilege
changes revoke grants. A store to a watched page can receive a scalar
permission only. Local range pointers end at a callback that can change
the authority. A read consumes live bytes.

Project the reusable accesses, including ranges, onto each page slot
and permission. Split at revocations. Inside a live interval each run
of equal keys needs at most one acquisition. An individually checked
access can add a lookup. For R runs and F such checks the total is at
most R+F. The two banks take 8 KiB plus two 64-bit masks. Every
nonempty slot belongs to a marked group of four. A refill sets its bit,
a page invalidation can only remove slots, and a bank flush clears all
marked groups and their bits. Thus a flush is equivalent to replacing
the bank by its empty value. Each visited group can be charged to a
distinct refill since the previous flush. Total flush work for H bank
flushes and A refills is O(H+A). Alternating pages
mapping to the same slot can still require one lookup per word.

[Independent Lean checks](test/proof.lean) prove the run and cut bounds,
a compulsory-miss lower bound (`PageGrant.lower`), equality from an
empty conflict-free bank (`PageGrant.from_empty`) and rejection of the
empty sentinel (`empty_slot_misses`). The list model assumes that the
permissions stay live in the interval. The tests check this correspondence
in the implementation. Scheduling and the flag scan use O(V+E) work and
space. Data-dependent instructions still pay for their actual effects.

### Composing preparation evidence

Two different starts in the same bytes can represent different rules.
Write `h` for the receipt of a start. It keeps the exact offset, length
and rule. Its lifetime key is a slot and generation. A uniform translation
key contains the virtual page, physical frame and source generation.
The [index](src/mem/index/mod.rs) interns the latter only for an
instruction contained in a single committed fetch. Crossing a page keeps
the ordered runs of the instruction.

For a region `A` let `G(A)` be its lifetime keys and `P(A)` its translation
keys. Composition takes union in each component. This has the empty pair
as identity and is associative and idempotent. At a fixed owner state,
any enumeration with exactly the union's members gives the same validity
condition, because each obligation is a membership test. In particular the
same key appearing twice creates one obligation. Order-sensitive owners
retain their ordered visits. A probe cannot establish a committed fetch.

Let bit i describe the observed edge from i to i+1. Initially every
bit is zero. A bit is inserted after observing that exact fallthrough
or arm of a forward direct branch. The destination is chainable and has priority
to run under scalar dispatch. Replacing either endpoint deletes the
bit. Publishing a higher-priority entry or scheduling a stream at i+1
also deletes it. These operations commute for disjoint pairs.

For a shared link, both starts have the same slot and generation. A
grant for the source therefore covers the destination while that grant
is current. Otherwise both owner stamps must match the record of the
successful check. Epoch changes revoke the mapping proof and slot
retirements change the revision. A word has only one stamp for checked
links. Installing a different stamp first empties its checked mask.
It follows by induction that the consecutive set bits from any authorized
start give a valid path while both owners stay unchanged and every
interior branch selects the linked PC. Taking another arm ends the
slice on that branch. Indirect edges compare the computed PC outside
the slice.

The operational counterpart is
[`Execution.runBatched_eq`](proof/Execution.lean): a paid prefix
followed by the run from its final state under the residual grant equals
the run of the whole grant. The final state belongs to the second
prefix, charges and retirements add, and effects concatenate in order.
The Rust checks that construct the inputs are tested separately.

Constructing a new plan still reads its d starts. A retained cover with
p page keys and s generation keys needs O(p + s) checks at publication.
A single page with one shared generation therefore costs O(1) at
publication regardless of d. Setting or clearing a link costs O(1).
Guest effects and first-time decoding have their own costs.

### Which regions to join, and when to look

A tree joins regions along observed transfers. `tree_eq` holds for every
choice, so the choice only matters for cost. The size of a tree is
bounded, therefore an edge taken early can keep a later one out. Edges
are joined by falling frequency, and one that does not fit is undone and
skipped. A new tree replaces the old one at its root only if more of the
observed transfers stay inside it; the number of its instructions says
nothing about that.

The frequency must be that of the work. A sample taken when a grant
begins sees what follows a fault, an interrupt or a system call, and
never an edge in the middle of a long loop. So a grant ends where the
next sample is due. The points are then evenly spaced in paid work, and
an edge is seen in proportion to how often work passes it. Ending a
grant early is free of meaning by `runBatched_eq`.

### What a saved copy still pays

A review takes a start for its visits over all requests, not for being due
in that very request: whether a start that is due in every third request is
due now is chance, so each review would find others. The count is constant:
about where the visits have cost what a translation costs.

A copy of a saved machine repeats the requests that warmed the original.
With the evidence copied along, a start just below the count would reach it
in every copy, although only the original had paid for the wait. The
evidence is therefore dropped when a machine is saved, and the request
number is kept. `copy_quiet` shows that a start which the original refused
after R requests is refused by the copy for R more, if it is visited
equally often in each. Visits vary a little from request to request, and
trees are weighed by samples, so some translations remain in practice. They
are measured in
[the Linux notes](linux/ARCHITECTURE.md#starting-from-a-saved-machine).

Requests are counted from the last change of work. A request between two
reviews that asks for many translations runs code that none before it ran.
Counted from the first request of the machine, that code would wait for a
review far away, and `review_wait` would bound its cost only by all the
requests that never ran it.

### Undo that is paid once

Every request ends by returning memory to the checkpoint. Copying each frame
at its first write in every request pays one page of copying per written
frame and request. The checkpoint does not change between requests, so
neither does the copy: `rollback_kept` shows that a copy made at the first
write of the first request that touches a frame serves every later rollback.
N requests over the same D frames then cost D copies to save instead of ND,
and still ND to restore, as those bytes did change. A frame that was all zero
at the checkpoint needs no copy at all. Only a new checkpoint drops them.

### Page grants without a page walk

Compiled code may touch a page again without its owner while three facts
hold: the mapping still gives the page the same frame and rights, the
frame's storage has not moved, and, for a store, nobody has to hear of
it. The full system gets them from a watched page walk
(`generation_keeps_walk`). The memory of a process has no walk. Its page
map changes only in the owner's own calls, so:

- Every change of a mapping or of its rights revokes all grants. Storage
  grows only together with new mappings, so moving it is covered.
- A grant to store is given only for a frame without a watcher. The index
  of placements counts each frame that gains its first watcher. A
  different count at the next entry of compiled code revokes the grants
  to store. No placement is made while compiled code runs, so the count
  cannot change between two of its stores.
- A grant is filled only behind an access that the owner completed.

By induction over the accesses each one either goes through the owner or
satisfies all three facts, so its value, fault and notification are the
owner's. The two other observers of an access, an external memory and a
connected address hook, get no grants at all.

### Preserving a device deadline

The [dispatcher](src/exec/mod.rs) starts with caller credit
`b` and an allowed interval `g`. Its floor `f = b - g` is the credit
reserved beyond the deadline. After `k` paid operations the same interval
has `(b - k) - f = g - k` units left. A new instruction fetch, call or
return inside a stable window does not move the device deadline.
Continuation requires positive credit above the floor, ordinary execution
policy, the same address window and no pending stream or protected entry.
A non-chainable instruction gets a single attempt. Exceptions, system
operations in a scalar slice, an uncovered interrupt deadline and
exhaustion return control to the owner. Code eligibility is independent of this clock argument.
The dispatch hint grants no access to any operation or memory.

### One scalar slice per paid prefix

Let `i` be the first authorized start, `g > 0` the remaining grant and
`j` the last start of the verified fallthrough. The [scalar
loop](src/exec/scalar.rs) takes the inclusive slice ending at
`b = min(j, i + g - 1, i + OBSERVED_LIMIT)`. Without a current proof it uses `b = i`. An
unplaced instruction is represented by a singleton. A [row](src/arch/x86/step.rs)
holds only facts from its own placement. The decoder remains responsible
for instruction length, register widths and the classification of control
transfers. Relative branch destinations and the next PC for LEA use the
same wrapping arithmetic as the individual step.

Classifying a row once is valid for the lifetime of the node's
dependency. Its decoded operands determine the handler. Registers, flags
and effective addresses are evaluated at execution. A relative branch
stores its own PC, length and target. Its next PC depends only on that
row and the current condition. A forward
branch with no active observation and no entry proof cannot start a
back edge or end a streak. Omitting that observation is the identity on
the scheduler. All other branches keep the original observation point.

For \(r\) executions of \(d\) admitted instructions in one stable interval,
classification costs \(O(d)\) and the selected actions still cost
\(\Theta(r)\) plus memory and owner effects. Count each replacement or
graph renewal as a new admission. Permission probes in RAM need at most
one walk per distinct virtual page within an execution epoch if their
slots do not collide. Reusing a probe cannot discharge a committed fetch.
A change to any watched entry, translation context or privilege ends
the epoch. Colliding pages can still require a walk per probe.

After fetching a row the iterator has `r` rows left. Its current ID is
`b - r`. Inductively, exactly `b - r - i` earlier instructions completed.
Each earlier step reached the next row. Each step that could change execution
rights checked the owner epoch and placement revision before continuing.
A failed check returns the completed step to ordinary settlement. An
operand fault returns the failing PC before charging any successor.
Only the endpoint can leave the linked path or be an unretired REP element.
The caller debits one attempt before the grant. Each continuation is
one additional paid start and one placement hit, whether it eventually
retires or faults. At a settlement point the earlier remaining budget
minus the current one counts these extra attempts exactly. After a
refused stream the next settlement starts from this new budget. A
successful stream accounts for its own work and ends the scalar grant.
Interior branches see the previous retirement count plus their exact
prefix length. On ordinary completion the initial eligible root receives
the extra promotion credit once, using the original and remaining scalar
budgets. The difference excludes streamed instructions. A stream enters
before scalar admission. Its own root receives the arrival and the same
bounded credit for the completed prefix, once per successful transfer.
At a due review the actual incoming edge passes to ordinary admission
before another transfer can consume it. A waiting root can reach its
doubled threshold on this same accounting. A root with
an outstanding or declined offer cannot earn another offer this way.
This scheduling
decision cannot change the grant or authorize a fetch. The [cut tests](test/unit/system/pc.rs) compare the full CPU,
a data word and both counters to single-step execution.

Binding one row takes constant work with amortized O(1) vector insertion.
Replacing it takes O(1) work with no successor scan. For `d` observed
starts the additional storage is O(d), bounded by the existing start
limit. A slice needs O(1) temporary storage. At most nine 64-bit words
cover the 512-link lookahead, even at a misaligned start. A fault at the
first step still has a bounded setup cost. For `s` scalar attempts the
cursor makes exactly `s` dispatches and O(s) work besides individual
effects, scheduling and ordinary entry checks. The number of new slot
checks can still be linear under repeated invalidation or changes of
destination. This is a refinement argument for the
Rust implementation. The Lean prefix lemmas above concern the abstract
cost and observations.

### Ordered memory effects

A [transfer](src/mem/repeated.rs) describes \(n\) whole groups of
\(q\) words, each \(b\) bytes, with \(1\le q,b\le 8\). The stride is
\(w=qb\) or \(-w\). The owner intersects the paid prefix with both page
bounds and the logical reservations. Both operands resolve before the
first effect. A comparison may have two read-only operands. A scan
includes the first stopping word or pair and never crosses a page.

For a copy with overlap, let \(d\) be the distance from the first read
to the first store in traversal order. A positive distance can feed
later reads. If \(d\ge w\), the first \(d\) bytes supply a seed. After
\(k\) output bytes the next \(\min(d+k,nw-k)\) bytes are available.
Doubling gives logarithmically many disjoint range copies. When
\(0<d<w\), copy one group at a time if all loads precede the stores,
and one word at a time for alternating operations. In either case the
last stored group contains the last observed load values, even when the
original source was overwritten. Total byte work can be \(\Theta(nw)\).

Both executors use the [same REP transfer](src/exec/interp.rs).
A zero count costs one unit, accesses no operand and retires once.
Otherwise each completed element costs one unit, including a single
element between two page boundaries. A refused first element changes
no state. A later refusal preserves the paid prefix and its updated
indices. A fault in a repeated comparison restores the original flags.

Let `n` be the paid units and `r` be one on completion and zero on
a partial transfer. The generated prefix already charges `r` for this
operation. The [frame](src/jit/frame.rs) subtracts `n - r`
from the credit and accumulates the same amount as unretired work.
Thus the dispatcher charges the actual units and retires exactly the
completed instructions across all transfers. A partial REP keeps its
PC and the preceding retired edge. Only completion supplies a fallthrough.
A prepaid suffix can run only if its full bound still fits the reduced
credit and the executable epochs still match. The number of owner
probes scales with the number of fragments, plus a possible refusal.
The actual copy or comparison still costs up to the bytes touched.

For an ordinary [loop](src/exec/stream.rs)
of \(L\) instructions, at most \(\lfloor G/L\rfloor\) laps fit before
the next device or budget boundary. Each induction register changes
once per lap by a constant. For effective address \(B+2^s I+c\) the
stride is \(\Delta B+2^s\Delta I\). Apply any updates before that access
to the first address. Exclude scratch registers from all addresses.
The ordered accesses must exactly cover the group.

A final comparison clips the grant at the first possible change in
order, including the threshold lap. A decreasing counter can instead
supply the only arithmetic flag update. A no-borrow return includes the
first subtract that borrows. The final arithmetic operands determine
the actual successor.

Inside a bound region a taken edge can use the same proof, from the
current inputs, without entering the instruction dispatcher. Follow
the taken ordinals in the immutable graph. On the first request the
bound version indexes the possible transfer shapes by ordinal. The
body limit is fixed, so this takes linear work and space in the plan,
then constant time to select an entry. The version owns the derived
expressions, never a prior translation or a value read from RAM.

For an access at ordinal i, subtract its signed byte position within the
group from its effective address. Add the deltas of the base and scaled
index updated before i. All such normalized expressions must agree with
the first access on their respective side. Identical register expressions
and displacements agree on every entry. Distinct expressions still need
a live equality check. Check the low and high byte for wrap. Apply the
same rule to repeated fill operands, checking distinct live values.

The prefix table starts at the latch with zero reads and zero bytes
written. Appending an operation records its ordinal and increments the
appropriate count. Induction along taken edges gives exactly the last
operation and transfer sizes for each remainder, including a memory
comparison. This uses O(L) construction work and space with two direct
register lookups per address. Across K offers the structural work is
O(L+K) per cached shape, plus residual live comparisons, materialization
of changed registers, translation and actual byte traffic. Ordinary
discovery builds the same shape from current placements. The current
limit of twelve body instructions bounds L independently of guest work.
A distance test admits candidates from two remaining laps onward.
The test confers no memory authority. Only
a committed translation of ordinary RAM can participate. A write to
code, a watched page or an absent translation leaves the next operation
live. Scans stop at the first matching or mismatching word.

A search leaves in the middle of a lap, by a branch taken after its
comparison. While that branch is not taken the laps are complete, so if the
scan stops at element \(k\), exactly \(k-1\) laps are one transfer. The
stopping lap runs as ordinary code: it does not finish its updates, and only
its own branch knows the exit. The compared word must be the one loaded in the
same lap, before the comparison; a register compared before its load holds the
word of the lap before. A branch taken to stay in the loop leaves on the
opposite condition and is not such a search. After the last complete lap the
flags come from replaying its comparison and its updates in instruction order,
because a decrement keeps the carry of whatever ran before it.

For a [generated copy](src/jit/words.rs) let `k` be the
number of extra laps covered by the counter, the reserved turns and
the remaining room on both pages. Both first groups must already fit.
The copy includes `k + 1` groups. The final stored group contains the
last source values in guest order, including when the two ranges alias.
Reloading these bytes is internal to the write, so it needs no further
guest read. Reapply the original sign extension and register lane in
load order. No scratch register is an induction register or an address
input. Advance each induction register by `k` steps and execute the
original updates, comparison and branch once. That last lap already
has a reservation. Debit only the `k` extra laps. On any refusal before
the first write the ordinary memory operations are still live.

When a grant ends with r instructions left after the funded laps, take
only those r operations if the preceding branch returned. Authorize
all reached loads and stores of that prefix before changing memory.
A staged copy samples remaining loads before the paired stores. In an
alternating copy an unpaired load observes the preceding stores. The
bounded updates and their flags are reconstructed in order. An exact
cut publishes the actual last and next PC. A refused suffix preserves
the already committed laps. The Lean check `grant_split` gives the
decomposition. This is constant control per admitted group at the
fixed body limit and linear worst-case work for the observed bytes.

### Laps on memory cells, invariant slices and composed arms

The register tape above has no loads. A [lap on cells](src/exec/stream/cells.rs)
widens its state with words of memory. Each memory operand of the lap names
a cell: a fixed offset from an origin that no lap changes. An origin is a
register that ends the lap with the word it started with, because the lap
never writes it or pops back the word it pushed; the stack pointer as the
lap's calls, returns, pushes, pops and LEAVE have moved it; a copy of the
stack pointer, such as a frame pointer; a whole word read from a cell the
lap never writes; or the instruction's own address. Operands with one
origin either name the same cell at the same width or do not overlap. The
lap must leave the stack pointer where it found it, and only a call writes
and only a return reads a return address. A return must go to the address
its call stored.

Each cell is renamed to a register the lap does not use, so the lap is a
register lap and the same tape proves it. This tape follows the lap in
execution order, not by address, so a call, a return and a composed lap
may revisit or go back to an address. Before a grant the owner binds
every cell to its address, refuses the lap if two cells overlap or a cell
is not plain memory, reads each cell once into its register, advances the
tape and writes the changed cells back once. Plain memory is a resident
page with the needed rights, no watch and no code; device memory never
qualifies. The Lean check `cells_run` states that this agrees with the
laps on the full state whenever the lap touches only those cells, and
`cells_frame` that every other cell keeps its value. An origin read from a
cell stays fixed while that cell does, as `generation_keeps_walk` states for
watched cells. After a partial lap the stack pointer and each return
address are those of the last instruction paid.

An indirect call or jump reads its target from a cell or register that no
lap writes. By `cells_frame` the word is the same in every lap, so the
owner compares it with the target the lap took once, before the grant.
A region keeps the one callee it observed behind a call through a slot,
and the generated code compares the target on every call. A call into a
callee that is already compiled first adds the callee to the graph, so
the region still closes around the loop.

A byte cell lives in the top eight bits of its register, the rest zero.
An addition, subtraction, comparison or logical operation of a byte with
an immediate is then the same operation on the word with the immediate
shifted up by 56 bits. The word's result is the byte's result in the
same place, and its carry, overflow, sign and zero flags are the byte's
(`top_byte_add`, `top_byte_tests`). The parity and adjust flags differ,
so a later operation of the lap must write both before anything reads
them.

An invariant slice is an operation before the lap's first branch whose
inputs no lap writes or the slice wrote before it. Every writer of a slice
register is in the slice, nothing reads it before its first writer, and only
the slice reads it before its last. Each flag the slice writes is written
again outside the slice before any reader. The slice runs once before the
grant and the tape reads its registers as constants. A grant that stops
inside the slice recomputes the registers the slice wrote before that
point. `slice_run` gives the equation. The slice may hold operations that
the tape cannot model, such as an extension of a byte or a division. A
division writes two registers. It must be in the slice, and a division
that would fault refuses the lap before anything changes. A register
zeroed by XOR or SUB with itself reads nothing.

A conditional move is resolved as an arm. The lap takes the move or not
as its condition held when the lap was taken, and the tape claims the
condition at that step as it claims a branch, so the lap departs where the
condition would change. `held_run` states that the step with the choice
fixed agrees with the conditional step while the condition keeps its
value. Each lap offers both resolutions.

A loop whose arms repeat with a period of two to six laps is composed.
Twelve laps observed on a copy of the registers fix the arms; that many
laps form one composed lap, and the tape proves the composed lap. A lap
that would leave the observed arms is an exit of the composed lap, so a
wrong period only shortens the grant. `composed_run` states that \(k\)
composed laps are \(sk\) laps; `search_correct` already allows any stride
\(s>0\). A byte test of a bit below the sign bit sets every flag as the
same test of the doubleword does, so the tape reads it at that width.

A cell may also move with a period, when its address comes from a
register the lap changes: a ring of slots indexed by a counter, or a
pointer that flips between two slots. The owner then claims bits of the
registers an address depends on: their values when the lap is offered,
as many low bits of each as come back unchanged after \(s\) laps, for
the first \(s\) from one to eight that works. The low bits of a sum
depend only on the low bits of its terms (`low_bits_add`), and a mask, a
move, a doubleword write and an address keep what they can of the known
bits. Every address in the \(s\) laps is then a known word, so the
\(s\) laps are one lap on fixed cells. A move whose word matters only in
known bits becomes a move of that word; it changes no flag. A grant
checks the claimed bits first. `claimed_run` states that a lap which
agrees with the lap on fixed cells wherever the claim holds, and keeps
the claim, is that lap for every count. One lap is built for each set of
claimed bits. A jump through a table indexed by a claimed register goes
to a known word of the table, which the grant compares as for an
indirect call; the path of the \(s\) laps follows a copy of the
registers, and the lap built on it proves every step.

Every proof so far can stop a grant at any instruction, so each
instruction is one step of its tape. A whole lap gives this up: a grant
advances some complete laps and leaves at least two more to ordinary
execution. The first of those rewrites every flag, since each flag a lap
reads must have been written earlier in the same lap. The second rewrites
the registers that took their word from the flags. `rewritten_run` states
that two ordinary laps after any number of these laps end in the state of
ordinary laps alone. Three kinds of loop then fit on the tape:

* One instruction may be several operations. A vector addition is one
  addition for each lane, and each lane is a cell of the vector register.
  The widening product of doublewords keeps the low half of each product.
  The high half is clobbered, so nothing may read it before a lap writes
  it again.
* A system call that only answers, such as `getuid`, is a move of its
  answer. RCX and R11 are clobbered, so the lap must write them before it
  reads them.
* Many instructions may be a few. An inner loop whose branches depend on
  known words alone has a known count, and its laps compose into one
  affine map of the registers: `affine_run`, by `symbolic_run`.
* An inner loop may also run a different number of laps in each outer lap.
  If its registers keep their words, gain constants, or gain multiples of
  its counters, every register after \(n\) laps is one map of the start,
  of \(n\) and of \(n(n-1)/2\): `counted_run`. The latch compares words
  whose difference moves by one, so \(n\) is itself a linear form of the
  start. When \(n\) moves by a constant from one outer lap to the next,
  its triangular number follows a linear recurrence (`triangle_add`) and
  is one more coordinate of the state. The outer lap then closes, and so
  does a triangular nest. Its laps cost different amounts of work, so the
  work is a coordinate too, and the grant ends at a lap found by
  searching the closed form of the work paid.

Neither the degree nor the laps are essential. `tower_run` gives the state
after \(n\) laps when each word gains the one above it, for a tower of any
height: \(\sum_j \binom{n}{j} x_{k+j}\). `justified_run` replaces the steps of
straight code one by one, each under the claims that the steps before it
leave, and `meet_run` keeps at a join what every path claims. Cozaic uses both
to compile C (`ricebox/cozaic/src/compiler`).

A word holds a product modulo \(2^w\), from which an even divisor cannot be
taken out. `choose_halves` leaves odd divisors only:
\((2m-1)!!\binom{2h+b}{2m}\) is \(\binom{h}{m}\) times the \(m\) odd factors
among \(n,n-1,\ldots\), so every coefficient is computed in words. `choose_add`
takes \(\binom{m+n}{k}\) apart into products of coefficients of \(m\) and
\(n\); with it a trip count that is itself a sum stays in the same form, and
nested loops close at any depth. An exclusive or carries nothing, and four
consecutive numbers cancel in it, so the numbers below \(n\) reduce to the
last two bits of \(n\) (`toggled_below`), and a run to two such prefixes
(`toggled_run`).

Code that keeps variables in registers runs on another state than the program
describes. `related_run` asks for a relation between the two at every point,
and `housed_write` for the relation a register allocator needs: every live
value stands in its place, and a place whose value nobody reads again is free.

Generated code uses the same map alone: an inner loop whose count follows
no law closes all but its last lap in place, and the last one runs as it
is, for its flags.

A narrow word is followed before its reduction modulo \(2^{32}\), so that
its guards stay linear. The forms of the last lap start from that
unreduced word too: \(-1\) and \(2^{32}-1\) are one doubleword, but not one
summand of a whole word.

The path of a whole lap comes from running the decoded code on a copy of
the registers and of the bytes it stores. It only chooses the path; the
tape proves every step, and each grant decodes the code again and
compares. No compiled region has to hold the loop. The dispatcher counts
its arrivals at each address, follows the code from one that recurs until
it finds the loop's head, and advances from there. This is how a jump
table whose arms were compiled alone advances.

A lap is proved first with few claims. If that fails, every register and
every word of memory that comes back is claimed, and what follows from
the claims is computed once (`claimed_run`). A word the lap writes before
it reads is no state at all, and a word that changes becomes a cell. So a
buffer that each lap fills, sums, copies or scans in the same way costs
its size once, not once a lap. A grant compares the claimed words and
requires that no two of its addresses reach one byte.

The generated latch tests its condition once more after a grant. The
flags of a whole lap are not known, but a complete lap ends in the taken
branch, so the grant returns flags under which that branch is taken.

A proof reads only the registers its latch hands over. The unit tests
apply every lap with all other registers destroyed.

An offer costs more than a short run of the same laps in generated code,
and a latch does not know how long its loop will be. It asks once the loop
has run for the price of one look, or at once where the distance left is
known and worth it. That costs at most twice the better choice for every
length (`look_wait`). A look that does not pay doubles the work before the
next one, so all of them cost no more than the loop itself (`look_debt`).
This changes when a proof is asked for, never what it answers.

A register that the exit block overwrites before any read need not be
restored, so it may keep the word it had when the grant began. The last
lap still computes from it: the flags it leaves and the registers that
live on. A register is left stale only if every such value reads it
through a part that no lap changes (`kept_part`), as the difference of
two registers that move alike. Otherwise it is restored.

A step that reads the control state but leaves it alone is a fixed function
of the rest while the control state stays the same. `control_run` states
this for any step on a pair, and the interval ends at the first step that
writes the control state.

These laps are offered at a compiled latch. A program image's entry code
runs every lap of a loop it holds. When a host compiles regions, the back
edge of a loop whose lap is proved leaves the entry code at the loop's
head, and the owner no longer enters the entry code anywhere in that
loop. A program run without such a host keeps the loop in its entry code.

Measured on one host with loops of \(N\) laps, the ratio of the times at
\(N=1.6\cdot10^7\) and \(N=10^6\) is 0.6 to 1.3 for each of these
loops:

* a register counter, alone or with arms of periods three and two, a
  nested loop of four laps, or a 32-bit count up to a register bound;
* a counter in a stack slot, a locked add to a stack slot, a global word
  addressed by RIP, or four spilled locals compared against a slot;
* a cell located by a pointer read from a slot;
* a byte cell next to a word cell;
* a call to a leaf function, to a function with a frame pointer, or
  through a slot;
* an invariant slice with a byte extension, a shift or a division;
* a conditional move that alternates every lap;
* two cells, or a ring of four cells, chosen by a register the lap
  changes.

The same runner compares \(2^{18}\) with \(2^{24}\) laps, or
\(2^{22}\) with \(2^{28}\), for jump tables, vector sums, nested loops,
loops over a small buffer and a system call that only answers. The time
stays level there too, between 1.6 and 59 ms at the larger size. The
loops that remain linear are listed in
[`test/coverage/README.md`](test/coverage/README.md#open).

These loops are cases of `test/coverage/scaling.ts`, by area.

### Scope of the complexity comparison

For the certified zero and nonzero tests at fixed word width, dimension and guard count, the admission and first event are bounded independently of the number of skipped laps. Binary powering gives the upper bound \(O(1+\log(N+1))\) wide-word operations including state reconstruction, excluding mandatory external work. For \(b>0\) certified intervals summing to \(N\) skipped laps, concavity of \(\log(1+x)\) bounds the total by \(O(b[1+\log(1+N/b)])\) plus mandatory work; zero intervals contribute zero. At fixed width, each zero-exit guard has period dividing \(p2^{w-1}\) for any stride \(p\) certified with \(W(A^p-I)\subseteq2W\). This follows by repeatedly doubling the update and increasing its divisibility on \(W\). Passing only the ordinary degree test for a smaller stride does not give this period bound. It suffices to take the same ambient dyadic stride for every zero-exit guard. A nonzero-exit guard either fires within \(n\) laps or never fires, by its recurrence, whether or not it is periodic. Thus an actual first exit occurs before \(\max(n,p2^{w-1})\). For collections of intervals all terminated by exits, fixed width also forces \(b=\Omega(N)\); this is not an asymptotic speed claim for those collections.

For an unbounded family of terminating inputs with fixed dimension and guard count and \(w=\Theta(\log(N+2))\), the method using general low-degree factor lifting takes \(O(\log(N+2)\log\log(N+3))\) wide-word operations. Its bit bound is \(O(\log(N+2)\mathsf M(\log(N+2)))\), including state reconstruction and assuming the same geometric-precision model. The bound assumes that the paid budget has \(O(w)\) input bits and that a generating list for \(S\) is supplied if \(S\) is restricted; otherwise input reading and construction of that list are charged separately. Evaluating a fixed number of nonzero-guard steps by dense multiplication costs \(O(\mathsf M(w))\) bit operations. Even schoolbook multiplication gives \(O(\log^3(N+2))\) bit operations. This is \(o(N)\) against any implementation that actually visits each of the \(N\) laps; it is not a lower bound on every possible algorithm for the observation.

## Exact integral representation

Set \(B_j(X)=(X)_j\), \(P(X)=\sum_j (d!/j!)a_j B_j(X)\), and \(n_{\rm prec}=w+v_2(d!)\). The identity \(P(k)=d!f(k)\) gives an equivalence at each integer:
\[
2^w\mid f(k)\quad\Longleftrightarrow\quad 2^{n_{\rm prec}}\mid P(k).
\]
The falling-factorial basis is unitriangular over the integers, so common coefficient divisibility is the same in this basis and in the monomial basis. Changing any input coefficient by a multiple of \(2^w\) preserves the represented root set. If every coefficient of \(P\) is divisible by \(2^t\), divide the polynomial and modulus by \(2^t\). A zero polynomial at its working precision represents the whole domain.

## Which factor is necessary?

Take the nonzero primitive reduction \(\bar P\) over \(\mathbb F_2\), at a remaining precision \(M\ge1\). Write \(m_e\) for the multiplicity of \(X-e\) in \(\bar P\), for \(e=0,1\).

**Theorem.** The least possible degree of a monic factor \(Q\) in a factorization \(P=UQ\pmod{2^M}\), with \(U\) odd at every integer, is \(m_0+m_1\).

**Necessity.** Evaluating \(U\) at 0 and 1 modulo 2 shows it contributes neither factor. Hence \(\bar Q\) contains both factors with their full multiplicities. Since \(Q\) is monic, its reduction has the same degree.

**Sufficiency.** Choose \(\bar Q=X^{m_0}(X-1)^{m_1}\). The complementary factor \(\bar U\) is coprime to \(\bar Q\) and evaluates to 1 at 0 and 1. Lift the factors, keeping \(Q\) monic. Any lift of \(U\) still evaluates to an odd integer at every integer argument, so multiplication by it preserves divisibility by any power of two.

For a constructive lift, suppose \(Q\) is known modulo \(2^k\) and divides \(P\) there. Divide by the monic \(Q\) at precision \(k+\sigma\), \(\sigma\le k\), obtaining \(P=QU+R\). Compute
\[
\Delta Q = (R/2^k)U^{-1}\pmod{(Q,\,2^\sigma)}.
\]
The inverse exists by the coprimality condition. Choose the representative of degree below \(\deg Q\). Then \(Q+2^k\Delta Q\) divides \(P\) modulo \(2^{k+\sigma}\): the remaining correction is a multiple of \(Q\), and the product of two corrections contains \(2^{2k}\). Take \(\sigma=k\) until the last round.

For \(Q=X^2+bX+a\), monic division stays in the falling basis:
\[
Q B_j=B_{j+2}+(b+2j+1)B_{j+1}+(a+bj+j^2)B_j.
\]
Each division and quotient reduction uses \(O(d+1)\) arithmetic operations. Use the same delayed inverse schedule as for the general lift: after obtaining the current quotient shadow, refresh the carried inverse to the requested \(\sigma\) bits only if its precision is insufficient. One Newton step in the current quotient suffices; no inverse update or extra division is required at the end of the round. Summing over doubled precisions gives \(O((d+1)\log(M+1))\) word operations or \(O((d+1)\mathsf{M}(M))\) bit operations under the geometric-precision model. The degree criterion concerns this kind of factorization; it does not rule out other compressed representations when the sum of multiplicities exceeds two.

## Dyadic search

A node represents the rank class \(k=r+2^jY\) and an exact congruence \(P(Y)=0\pmod{2^M}\). Divide out common coefficient factors first. For a primitive polynomial, its reduction modulo 2 has some degree \(m\). If \(m=0\), it is odd everywhere and the node has no roots. Otherwise split into \(Y=e+2Z\), \(e=0,1\), if needed. These are disjoint and cover the node.

In a parity of multiplicity \(\mu\), the Taylor coefficient of order \(\mu\) is odd before scaling. After scaling by powers of 2 its valuation is \(\mu\); every higher coefficient has valuation greater than \(\mu\). Thus the normalized child modulo 2 has degree **at most** \(\mu\). There is at most one child of degree \(m\); if it exists, the other parity is a nonroot.

### The jump rule

Write \(P(\alpha+U)=\sum_i c_iU^i\). A jump through \(K\ge1\) bits needs all three conditions:

1. \(c_m\) is odd and **all** \(c_i\) for \(i>m\) are even. Equivalently, the degree modulo 2 is exactly \(m\), preserved by translation.
2. For each \(i<m\), \(v_2(c_i)\ge(m-i)K\).
3. \(m(K-1)<M\), equivalently \(K\le\lceil M/m\rceil\).

For any excluded shell \(v=v_2(U)<K\), the term of order \(m\) has valuation \(mv\). Every lower term has valuation at least \((m-i)K+iv>mv\); every higher term has valuation at least \(1+iv>mv\), including when \(U\) is odd. No cancellation is possible at valuation \(mv<M\), so every excluded point is a nonroot.

Inside the surviving class, substitute \(U=2^KZ\). If \(mK<M\), divide the polynomial and modulus by \(2^{mK}\) and solve the residual congruence modulo \(2^{M-mK}\). If \(mK\ge M\), every point of the class is a root. A residual jump therefore uses \(K\le\lfloor(M-1)/m\rfloor\); a terminal jump may reach \(\lceil M/m\rceil\). A separate sufficient terminal test at \(h=\lceil M/m\rceil\) is \(v_2(c_i)>(m-i)(h-1)\) and \(v_2(c_i)+ih\ge M\) for every \(i<m\): the first inequality excludes all outside shells, and the second makes the whole class vanish. For \(Y^3+8Y\pmod{16}\), \(h=2\) and the terminal test emits the class \(Y=0\pmod4\), even though the uniform staircase at depth 2 fails for the linear coefficient.

Both guards matter:

- For \(P(Y)=Y^2\pmod{32}\), taking \(K=4\) would incorrectly discard the root 8. The allowed terminal jump has \(K=3\).
- For \(P(Y)=Y^3-Y^2\), choosing \(m=2\), \(\alpha=0\) before accounting for the other parity would incorrectly discard the root 1. The cubic coefficient is odd, so that choice of \(m\) does not meet condition 1.

### Constructing the center and bounding the residual chain

When \(m=1\), the primitive reduction is linear. Its unique root parity \(e\) gives an auxiliary polynomial \(P(e+2Z)/2\) modulo \(2^{M-1}\), with odd slope and even higher coefficients. Lift its unique root by doubling precision to obtain the original root modulo \(2^M\). For \(M=1\) the parity itself is the answer. This is the direct simple-root case; it is not a sequence of \(M\) one-bit splits.

For \(m\ge2\), put \(t=v_2(m)\) and \(h=\lceil M/m\rceil\). Use the auxiliary-center construction below only if \(M>m(t+1)\). The other case needs no auxiliary equation: any nonterminal same-degree chain of length \(L\) has \(mL<M\), hence \(L\le t\). Under the large-precision guard, write \(M=m(h-1)+s\), \(1\le s\le m\). Then \(M-h=(m-1)(h-1)+(s-1)\ge t\). Therefore \(M-(t+1)\ge h-1\): the parity gate and the auxiliary polynomial modulo \(2^{h-1}\) are independent of the representative modulo \(2^M\).

Suppose a parity \(e\) can retain degree \(m\); then its root multiplicity modulo 2 is \(m\). Let \(g=D^{[m-1]}P\), the Hasse derivative, defined by \(D^{[a]}X^j=\binom ja X^{j-a}\). If \(T_j\) denotes the coefficient of \(X^j\) in \(P(e+X)\), the coefficient of \(Z^i\) in \(g(e+2Z)\) is \(2^i\binom{m-1+i}{m-1}T_{m-1+i}\). The linear coefficient has valuation \(t+1\). For \(i\ge2\), \(T_{m-1+i}\) is even, and
\[
 i\binom{m-1+i}{m-1}=m\binom{m-1+i}{m}
\]
gives valuation at least \(t+1+i-v_2(i)\ge t+2\). Consequently an integral auxiliary equation exists exactly when \(2^{t+1}\mid g(e)\). Then \(G(Z)=g(e+2Z)/2^{t+1}\) reduces to an affine polynomial of odd slope modulo 2. Its single root lifts by doubling precision. Lift to \(h-1\) auxiliary bits and set \(\alpha=e+2Z\); this gives the center modulo \(2^h\). A shorter query may only need the corresponding shorter certified precision. Centers that agree modulo \(2^h\) yield, at \(K<h\), residual coordinates that differ by an even integer, so the residual parity orientation is unchanged.

Now let \(L\) be the length of any **nonterminal** same-degree continuation from this node and \(a\) its offset. Repeated substitution and normalization give the staircase inequalities for depth \(L\) at \(a\); in particular \(2^L\mid g(a)\) and \(L<h\). If \(L>t\), the parity gate \(2^{t+1}\mid g(e)\) must pass. Also \(v_2(G(x)-G(y))=v_2(x-y)\) since its difference quotient is odd. Comparing \(a\) with the lifted center gives \(a\equiv\alpha\pmod{2^{L-t}}\). The staircase at any depth \(b\) is invariant under a translation by a multiple of \(2^b\): expand the coefficients by the triangular Taylor formula and use the reverse translation for the converse. Thus depth \(L-t\) passes at \(\alpha\). Taking the largest admissible nonterminal \(K\) leaves at most \(t\) additional **nonterminal** same-degree steps. If no positive jump is certified, there can be at most \(t\) such steps. At most one further step ends the chain by producing a terminal class or moving to lower degree, possibly in two children. For example, \(P=Y^2+32Y\pmod{1024}\) can jump four bits to center 16 and still needs to split \(Z^2+4Z+3\pmod 4\) to return \(Y=0\pmod{32}\).

### Cost across the tree

Contract each same-degree chain to one node of weight \(m\). At each strict branching or decrease, the positive child weights sum to at most the parent weight and each is strictly smaller. The resulting tree has at most \(2d-1\) nodes for \(d\ge1\), using the potential \(2m-1\).

For each \(r\ge1\), retain only nodes whose weight is divisible by \(2^r\), connecting each retained node to its nearest retained ancestor. This may be a forest. Each retained child antichain still obeys weight conservation. After dividing retained weights by \(2^r\), the sum of root weights is at most \(\lfloor d/2^r\rfloor\). The same potential bounds the number of retained nodes by \(2\lfloor d/2^r\rfloor-1\) when the forest is nonempty. Therefore, with \(j_{\max}=\lfloor\log_2 d\rfloor\),
\[
\sum_{v}v_2(m_v)
\le \sum_{r=1}^{j_{\max}}(2\lfloor d/2^r\rfloor-1)
=2d-2\operatorname{popcount}(d)-j_{\max}.
\]

Let \(\mathsf{M}(n_{\rm prec})\) be the bit cost of multiplying two \(n_{\rm prec}\)-bit integers. The total number of dense local transformations is consequently linear in \(d+1\), not \(d\log d\). Each such transformation costs \(O((d+1)^2)\) word operations. The auxiliary root and inverse lifts cost \(O((d+1)\log(n_{\rm prec}+1))\) per chain, where \(n_{\rm prec}\) is the starting shadow precision. This gives the general bound \(O((d+1)^3+(d+1)^2\log(n_{\rm prec}+1))\) word operations. For fixed \(d\), it is logarithmic in the width. With geometric-precision arithmetic and nondecreasing \(\mathsf{M}(n_{\rm prec})/n_{\rm prec}\), the rounds on one auxiliary lift have total bit cost \(O((d+1)\mathsf{M}(n_{\rm prec}))\), and the dense transformations give a general bit bound \(O((d+1)^3 \mathsf{M}(n_{\rm prec}))\). These are arithmetic-operation bounds, not timing claims.

### Canonical cover

When two sibling classes are both entire root classes, merge them into their parent. Repeat until no such siblings remain. This is required even if the primitive polynomial is not formally zero, for example \(X^2-X\pmod2\) vanishes at every integer. Dyadic classes are nested or disjoint, so the maximal all-root classes are unique. The interval query clips classes before taking the minimum and need not construct the cover.

For an additional periodicity check, for \(d\ge1\) and \(w\ge1\), let \(H=w+\lfloor\log_2 d\rfloor\). Since \(d<2^H\), for \(1\le i\le d\) we have \(v_2\bigl(\binom{2^H}{i}\bigr)=H-v_2(i)\ge w\). Vandermonde's identity then shows that \(2^H\) is a period of the Newton polynomial modulo \(2^w\). A least rank still need not fit in a w-bit word.

## Mechanically checked lemmas

[Execution.lean](proof/Execution.lean) uses Lean 4.37.0 and
only the implicit `Init` import. Copy this file alone to check it. In the
source tree the second command also checks the
[independent cases](test/proof.lean) and runs the model's own example.

```sh
lean -DwarningAsError=true proof/Execution.lean
make check-proof
```

Read the single file by definition name. Each row below gives the
statement to look for and its scope.

| Start at | What the theorem checks |
|---|---|
| `Execution.runBatched_eq`, `Execution.target_correct` | Skipping an interval that continues agrees with stepping for any budget. |
| `Execution.Formula.execute_eq` | A guard formula decided on an interval gives the same stop as stepping. |
| `PolynomialRoots.first_root`, `height_bound` | The first lap at which a word polynomial vanishes modulo \(2^w\), and the tree height. |
| `PolynomialRoots.Compact.leaves_bound`, `storage_linear`, `height_linear`, `degree_work` | A compressed root set has at most d classes, 2d−1 nodes and height d−1. |
| `PolynomialRoots.CosetDiff.insertCoset_partition`, `collapse_length_le`, `firstMatchCollapsed_eq` | Punctured cosets partition several guards exactly, with at most K+1 distinct truth patterns. |
| `PolynomialRoots.LinearBridge.observability_finite`, `unipotent_admitted` | A linear transition with \((A^s-I)^d\) vanishing on the observation gives polynomial guards. |
| `Execution.cells_run`, `cells_frame`, `slice_run`, `composed_run`, `control_run`, `held_run`, `claimed_run`, `rewritten_run`, `kept_part`, `symbolic_run`, `affine_run`, `counted_run`, `tower_run`, `choose_halves`, `choose_add`, `toggled_run`, `justified_run`, `meet_run`, `related_run`, `housed_write`, `triangle_add`, `low_bits_add`, `top_byte_add`, `top_byte_tests` | Laps on fixed cells, an invariant slice computed once, \(s\) laps as one, steps that fix the control state, a conditional step with its choice fixed, cells that move with a period under claimed bits, laps that leave flags to the two ordinary laps after them, a register left stale, an inner loop as one affine map, or as a map of its trip count, sums of any degree and their coefficients in words, exclusive ors of a run, straight code whose steps are replaced under the claims that hold there and at joins, values that move between places, and a byte held in the top of a word. |
| `PolynomialRoots.Budget.charged_nodes_upper`, `BitCost.total_little_o_linear` | Tree charges and the sublinear bit bound under the specified stage, width and multiplication hypotheses. |

The cost theorem takes explicit stage bounds as inputs. The derivation
above explains where they apply. The probability calculation, the Rust
implementation of the prefix cache, cycle detection and the link between
x86, Wasm and the abstract step are outside the formal statements.

The model uses a common step and cut. Weighted joins, bounded byte
streams and sparse forms are not separately proved here. Their
runtime checks still belong to the [execution suite](test/README.md).
The product uses fixed 64-bit words even when a theorem quantifies over
arbitrary precision.
