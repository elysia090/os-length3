# Mathematical derivation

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

The smaller inverse and correction operations each cost \(O(q^2)\). The round does not invert in the new quotient at the end, which would require another high-degree sweep or extra information about the full quotient. With \(q\le u\), fixed \(n\) and guard count, \(d=O(w)\), and precision \(O(w)\), the general factor lift costs \(O(w\log(w+1))\) wide-word operations. At geometrically increasing precisions it costs \(O(w\,\mathsf M(w))\) bit operations, provided \(\mathsf M(b)/b\) is nondecreasing and operands are restricted to the current precision. The completed round precisions have sum less than three times the final precision: the exact doublings before the last round sum to less than twice its starting precision, and the final precision is charged once. The fixed-degree root solve adds \(O(\log(w+1))\) wide-word operations; state reconstruction adds \(O(1+\log(N+1))\) wide-word operations where \(N\) is the number of skipped laps. This general factor lift is an algorithmic construction, not a feature claimed for the current Sods Rust implementation.

### Scope of the complexity comparison

At fixed word width, dimension and guard count, the admission and first event are bounded independently of the number of skipped laps. Binary powering gives the upper bound \(O(1+\log(N+1))\) wide-word operations including state reconstruction, excluding mandatory external work. For \(b>0\) certified intervals summing to \(N\) skipped laps, concavity of \(\log(1+x)\) bounds the total by \(O(b[1+\log(1+N/b)])\) plus mandatory work; zero intervals contribute zero. At fixed width, each zero-exit guard has period dividing \(p2^{w-1}\) for any stride \(p\) certified with \(W(A^p-I)\subseteq2W\). This follows by repeatedly doubling the update and increasing its divisibility on \(W\). Passing only the ordinary degree test for a smaller stride does not give this period bound. It suffices to take the same ambient dyadic stride for every zero-exit guard. A nonzero-exit guard either fires within \(n\) laps or never fires, by its recurrence, whether or not it is periodic. Thus an actual first exit occurs before \(\max(n,p2^{w-1})\). For collections of intervals all terminated by exits, fixed width also forces \(b=\Omega(N)\); this is not an asymptotic speed claim for those collections.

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

[DyadicRoots.lean](proof/DyadicRoots.lean) is the single entry point for the
proof modules. The only external Lean dependency is `Init`. From `ricebox/sods`,
use the pinned Lean 4.27.0 toolchain to build the package with warnings treated
as errors:

```sh
lake -d proof --no-cache --wfail build
```

The modules follow the dependencies from arithmetic to execution:

- **HasseCentre**, **DegreeWeight**, and **DyadicReview** check the Hasse
  translation and residual search, weighted degree bounds, finite-difference
  membership, the first-nonzero cutoff, Newton representation, and earliest
  admissible event selection.
- **EffectiveDegree** and **UndoubledCyclicBound** check the doubled and
  undoubled effective-degree bounds. The undoubled proof minimizes only over
  coefficients that survive at the word width and checks that strict
  off-diagonal contributions cannot cancel that minimum.
- **CayleyHamilton** constructs the determinant and adjugate over a commutative
  ring, proves the characteristic recurrence by right substitution, and
  derives the initial-orbit span and scalar recurrence. **IntegerLift**
  constructs the integral coordinate cover without requiring independent
  module generators. The doubled and undoubled degree theorems apply to
  canonical observations of an admitted word module.
- **PolyDivHorner** implements monic division and the one-pass falling-factorial
  sweep. Its coefficient identities and round-length bounds feed the
  factor-correction proof. The width-clipped sweep produces the same residues
  as integer arithmetic and is checked to keep its retained coefficients in
  the word range. The high-degree input is processed once per round.
- **BitCost** proves the geometric precision charge, combines explicit upper
  bounds on the six stages, and proves the little-o comparison for every
  fixed multiplier of modeled work, with regular bit multiplication and
  logarithmic width. **StageBounds** exposes the connection between an
  implementation's operation counts and the cost model.
- **Observation**, **GuardIndex**, **FirstNonzero**, and **RankTwo** check
  observation windows, sharing and selection of guards, and exact nonzero
  queries. **Multiwidth** certifies capped valuations of an already
  certified search tree at several precisions.
- **PaidExecution** defines the canonical tick and checks the order of paid
  cuts and exact resumption. **DispatchCost** accounts for routing marks in
  the finite snapshot model. **FundedPhases** combines phase clipping,
  observation, first-event selection, and precision-sensitive accounting.

The Lean check does not establish refinement of the Rust decoder, runtime,
or Wasm emitter, or a wall-clock bound. Required external observations and
outputs are separate costs. The admitted word-module interface identifies
the actual observation module and torsion; it is not a proof of extraction
from an arbitrary x86 program.
