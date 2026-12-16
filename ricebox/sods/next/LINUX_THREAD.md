# First Linux thread services

These are services that acknowledge an already recognized Linux request.
They are not a raw x86 dispatch loop. The scheduler and guest architecture
still need to connect the actual `SYSCALL` retirement, saved registers,
one-shot canonical reply, and later FS-relative memory operands.

The exact pinned Bash ELF (SHA-256
`b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f`)
plus the saved committed **old Sods** stream establish this order for the
locked empty-environment workload, at its placement bias `0x400000`:

| Retirement | RIP | Decoded request |
|---:|---|---|
| 50,251 | `0x5192d5` | 158, `arch_prctl(ARCH_SET_FS, tls)` |
| 50,262 | `0x513e96` | 218, `set_tid_address(clear_child_tid)` |
| 50,470 | `0x511064` | 2, first open of `/dev/tty` |
| 50,527 | `0x513792` | 16, `ioctl(TIOCGWINSZ)` |

The transfer records total 606,107 retired instructions. These are dynamic
sites of the old route; the two first syscall numbers and operations are
decoded from the actual file bytes at the observed PCs. Native `strace`
was denied by this environment. No alternate debugger was used; native
Bash's exact syscall order has not independently been traced here. Legacy
Linux service rules were read as reference only. They model `/dev/tty`
without a controlling terminal, not a path read from the host.

`execution::linux_thread` decodes only syscall 158 operation 0x1002 and
syscall 218. The first installs a valid FS base in the declared Linux LA48
guest window, or returns -EPERM without changing it. The second registers a
full guest pointer without dereferencing it or writing memory and returns
this owner's positive virtual TID; zero clears the registration. Other
operations are explicitly outside this service. A tentative typed operation
borrows the owner exclusively; dropping it is inert, and acknowledgement
consumes it exactly once. This is deliberately not a second execution
ticket. The eventual adapter supplies an authenticated canonical request
and calls acknowledgement only after its existing ticket is consumed.

```sh
RUSTFLAGS=-Dwarnings cargo test --locked --offline --test linux_thread
```

A separate GNU-linked Linux ELF verifies low-word syscall/command widths,
actual FS-relative reads before and after an invalid base change, native
`gettid` equality, non-dereferencing registration of a regular, unmapped,
and zero address, and an unchanged target canary. The oracle invokes only
its own native process ABI; the modeled service does not call host syscalls.
Exit-time clear/wake, other arch_prctl operations, terminal/file services,
remaining x86 and new whole Bash are not in this module.
