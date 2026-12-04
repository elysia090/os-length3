# Regular-file readv: snapshot before output

This changes only the static syscall's regular-file descriptor path
(including positional vector reads). Devices, writes, pipes and the mapped
syscall table keep their own contracts. In particular it is not a change
to raw address-size checks, MAX_RW_COUNT policy, or file lifetime checks.

The old path first read all iovec records to validate their memory and
signed lengths. It built a clipped snapshot (not used by file reads), and
then read a base and an **unclipped** length again from guest memory for
each attempted span. Let V be the validated list of raw pairs in order.
For a nonnegative signed 64-bit length, converting either its signed or
unsigned reading to a Number gives the same number. Therefore in a call
whose metadata does not change, substitute the original pair V[i] for
each repeated read, and remove clipping and summing from the file path.
Both paths call the same scalar read for each pair, preserving the first
short result, prefix on a subsequent EFAULT, positional offset behavior,
and independent lifetime check on each span. A later ReadLifetimeError
is not EFAULT and is never turned into a successful prefix.

Without the stability condition the old reread is wrong: an earlier
output can overwrite a later iovec. The new route retains the original
V for the whole call, matching Linux's import-before-output behavior.
For a file holding sixteen zeros followed by x, the first vector points
at the 16-byte second vector record and the second vector points at a
separate one-byte destination. The result is 17 including x, not 16
with an overwritten, empty second vector. This does not imply snapshot
atomicity against concurrent modifications of metadata during import.

The bounded metric here is **guest descriptor words consumed**, not
physical host loads, machine instructions or allocator work. On a
successful full read with K independently required vectors, arbitrary
base and length values can alter the count, target bytes, or validity.
In the scalar 64-bit word model both words per vector must therefore be
read in the worst case. For K reached vectors the old implementation
makes 4K such reads (2K for preflight, 2K for the live reread), the new
implementation makes 2K. If a short result ends after M attempted
spans, the respective counts are 2K + 2M and 2K. Output copies and
metadata snapshot storage are separate; no global lower bound is claimed.

The native/Sods guest differential fixture is [file_readv.c](../programs/file_readv.c).
