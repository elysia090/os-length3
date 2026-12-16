# Checked loaded successors

An ordinary indirect transfer with a read-supplied target admits one exact
Qword read from the original state and distinct tentative GPR updates.
It cannot publish a store or change flags. A register-target transfer still
cannot combine its target with a load or GPR update in this profile.
The decoder gives a long-mode near return such an effect: read the target
at the original RSP and tentatively advance RSP by 8 plus any unsigned
16-bit stack release. Protected returns retain their separate checked
descriptor/control meaning. CET, non-LA48 targets, and architectural
exception vector delivery are outside this user-mode profile.

The existing frontier compiler projects the address first. The verified
owner then checks every byte of the owned read. Only the successful word
is given to the verified transfer which computes the candidate target and
GPRs. The execution frontier validates the target in the lower user
address profile before publishing any register or RIP change. It does
not attempt the destination fetch, even with leftover fuel. A zero grant
does not read or update. The first denied byte produces one attempt,
zero retirements and unchanged state; a target outside the declared
profile returns a nonarchitectural rejection and publishes nothing.
Skipped stack-cleanup bytes are not demanded.

The pinned Bash return at `0x513d01` consumes the actual earlier CALL
word `0x513e5f`, not a reconstructed return constant. Its one owned read
publishes RSP+8 and RIP while preserving the other registers and flags.
The following authorized effects reach the raw syscall bytes at
`0x5192d5` with RAX=158 and RDI=0x1002. The exact example receipt is
50,295 used and retired. The Linux service is not invoked and Bash has
not reached I/O or exit.

Native tests compare 60 returns including unaligned and split-page
source words. Independent owner tests check zero and overfunding,
first/later byte denial, out-of-profile targets, and exact authority.
The generated Wasm tests exercise the two form-independent phases, the
original address, and the exact loaded target and tentative RSP.
`proof/LoadedTargetCut.lean` proves the normalized funded publication
and observation order and gives alias and early-publication witnesses.
The raw x86 implementation, device memory and hardware exception
semantics are not proved by that model.
