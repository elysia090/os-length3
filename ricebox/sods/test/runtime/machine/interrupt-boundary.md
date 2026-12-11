# Optional protected CPU supervisor notifications

The [offline protected supervisor package](../../../src/machine/supervisor/README.md)
is the typed entry. `make protected-irq-boundary-check` independently builds a
metered zero-import Wasm artifact and executes real protected-mode bytes.
Only that test artifact records work counters. The unchanged normal entry
is documented in [the flat protected CPU](README.md).

There is one CPU and at most one scheduled or pending notification. The
booted, bound supervisor explicitly enters this profile before execution.
Ordinary register/RAM operations, CLI and STI under the existing flat
supervisor gate are known effects. Each successful retirement costs one
positive virtual tick; a tried but failed memory operation can count as
issued without using a tick, moving RIP or expiring STI inhibition. Native
cycles, the userspace wall clock and translated-program limits are unrelated.

This is not a PIC/APIC or timer device, injectable vector, IDT handler, HLT
wake-up, event after an asynchronous wall timeout, or Linux kernel support.
When an event can be offered the CPU is unchanged by the notification
itself. Instead, after the prefix has actually completed, it is handed to
the existing synchronous supervisor. The dispatcher then preserves that
position until the notification is read. The trusted raw embedder must not
modify RAM behind the API while observing or comparing this checkpoint.

## Raw opt-in surface

| Call | Meaning |
| --- | --- |
| `irqBoundaryEnable(now)` | Enable once before any direct execution, with a chosen initial unsigned virtual instant. The boot and raw table must already be bound. |
| `irqBoundaryArm(due)` | Allocate one non-reused positive identity, or return 0 when another request or unread notification exists. Eligibility is tested only on a reached boundary. |
| `irqBoundaryDrive(units)` | Commit no more than the requested issued units, keeping independent retired/time counts. Drive(0) reports Budget and changes nothing on a live CPU. |
| `irqBoundaryPoll()` | Inspect the current reached boundary without executing anything. This explicit operation can latch/offer even with no instruction grant. A truly stopped/Faulted/Halted CPU is not driven. |
| `irqBoundaryTake()` | Return a ready supervisor notification exactly once, or 0. Taking it is not CPU delivery. The run at Offer supplies the exact IP and completed state. |
| `irqBoundaryLeave()` | End this mode only if no scheduled, pending or unread event remains. After work the same CPU cannot restart a fresh virtual clock. |
| `irqBoundaryField(index)` | 0 virtual instant, 1 issued in last nonzero drive or explicit poll, 2 retired in it, 3 offers (metered only), 4 none/scheduled/pending/unread (0/1/2/3), 5 STI inhibition. Values are unsigned; a Wasm JS binding reads i64 via `BigInt.asUintN(64, value)`. |

Results of the optional drive/poll: 0 unavailable, 1 Budget, 2 Offer,
3 precise fence, 4 virtual clock limit, 5 existing machine stop (inspect normal
CPU status / vector), 6 waiting for the previous supervisor notification to
be taken. No result is added to the ordinary documented `cpuStatus` ABI.
Old `dispatchUnits` and `requestWindow` cannot circumvent the entered
profile; they behave unchanged for ordinary callers that did not opt in.
An instruction at a fence is not executed by the profile. E.g. an HLT at
current IP has a fence in preview, and the ordinary executor may retire the
HLT and advance IP after preview is explicitly left.

Boundary order: if the machine is already stopped, nothing is offered.
Otherwise, on an admitted active drive/poll, latch due at the current actual
time, then offer once if not masked/shadowed. Only after that consider the
budget and next action. A known dynamic operand failure returns the exact
completed prefix, not the end of an imagined longer prefix. No wrap of the
virtual instant. A branch, HLT, UD2, unsupported instruction, or unresolved
operation in this experiment fences rather than speculating any retirement.

The one-shot path uses the scalar retirement loop; the periodic prefix
below is limited to one source under the stated conditions. Gate metadata
may not authorize an operand, infer success from a guessed next IP or cache
raw mutable code bytes. Device scheduling, controller priorities, delivery
and workload speed are separate checks.

## Periodic source over an ordinary arithmetic prefix

The same optional artifact can instead arm **one** periodic source with
`irqBoundaryPeriodic(first, period)`; `first` must not be earlier than the
current virtual time and `period` must be positive. This is not the old
one-shot arm plus a timer which silently queues kinds of work. While a
periodic source owns the slot, one-shot arm and another periodic arm refuse.
Repeated due expiries set one pending bit; the interval has no other
observable event effect, time read, DMA, delivery callback or device state.
`irqBoundaryPeriodicEnd()` cancels only a future/exhausted source with no
already-due, pending or unread obligation. A reached safety fence with
pending work remains a stop for the supervisor, not authority to skip,
drop or run unknown guest operations.

For known ordinary register instructions, at a reached boundary choose the
minimum of three fixed list items: remaining grant, representable clock
range, and the first accessible deadline (or the next STI-shadow-clearing
retirement). When IF masks a periodic event, its expiry is not a cut unless
another observer can see it; this profile disallows that observer inside
the span. A retired CLI/STI cuts the prefix immediately, using the same
existing architectural step. Unknown operations, branch, return, HLT and
even known memory operands fence **before** execution in the periodic
variant. No new architectural privilege, CPU access, or hardware IRQ mode
comes from scheduling a deadline.

The timer is advanced only by the completed prefix. If its old next edge
`d` was reached at time `t`, its first subsequent edge is
`t + (period - ((t - d) % period))`, checked for overflow. This folds all
unobserved expiries without ever representing their number. If no later
u64 edge exists the pending bit still represents that final arrived
edge. No wall time, machine cycles or actual PIC delivery is implied.
The supervisor offer and ownership rules used by the existing one-shot
profile are unchanged. The optional status 7 means notification identity
exhausted; the pending event has not been consumed. Status 5 remains a
genuine existing stop, status 3 a precise-side fence, status 4 a clock cap.

Fields 9 and 10 report whether a representable next edge exists and its
unsigned time (0 if missing). For tests alone, the metered build also
records field 6 prefix queries, 7 list slots examined, 8 nonempty folds
and 11 advancement checks, including empty ones. The normal opt-in artifact
returns zero at those diagnostic indices. Measurements count work, not time.
Everyday arithmetic is still really decoded and retired; it does not pay
one list scan per instruction. The one-shot path remains the
unchanged runtime reference; an independent eager step-by-step model is used
only by tests. The six-state general sparse index and any real-device
integration are different, unimplemented work.
