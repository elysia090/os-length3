# muk

A small x86-64 Linux container runner in C. It takes an OCI bundle (`config.json` and a root), makes its box, starts
its program and waits for it. It needs no C library: it is one static program made of its own sources and the headers
in [`../toolchain`](../toolchain/).

It reads no image, keeps no list of boxes, writes nothing about one, and handles no terminal. Where there is no Linux
underneath, the same binary runs on an unmodified Linux kernel in a [Sods](../sods/) machine.

```
sh ricebox/toolchain/build.sh ricebox/muk/src/muk.c target/muk

muk run [-b BUNDLE] [--console-socket PATH] [--lend PATH]... [--ids FIRST-LAST] [--cgroup DIR] [ID]
```

| Option | Meaning |
|---|---|
| `-b BUNDLE` | The bundle's directory. The current directory when not given. |
| `--console-socket PATH` | A listening UNIX socket that is sent the other end of the box's terminal. Needed when `process.terminal` is true, refused when it is not. |
| `--lend PATH` | A path of the host's, with what is under it, that `config.json` may name. |
| `--ids FIRST-LAST` | The host's users and groups a box may be. |
| `--cgroup DIR` | The cgroup the box is made in. |

muk ends with its program's exit status, or 128 plus the signal that ended it. A bundle that is refused ends it with
status 1 and one line that says what was refused.

How it is built and why it does things in the order it does is in [ARCHITECTURE.md](ARCHITECTURE.md).

## Compatibility

A bundle is read and run as `runc run` does it. The tests run the same bundles under both and compare what each box
says of itself, line for line. Where muk is stricter it refuses in words; it does not differ quietly.

- A null member is an absent one. A member given twice is the later one.
- A mount on a link lands on what the link leads to inside the box. A missing working directory is made. A mount
  through a link whose target is missing is refused, where runc makes the target.
- `consoleSize` is ignored without a terminal. With one it must fit Linux's 16-bit sizes.
- Members OCI 1.2.1 does not name are skipped, as its
  [extension rule](https://github.com/opencontainers/runtime-spec/blob/v1.2.1/config.md#extensibility) says. Members it
  names and muk does not act on are refused, as are other spellings of a known name (runc would read those).
- `config.json` must be shorter than 1 MiB. The input buffer reserves its last byte for a terminating NUL.
  The buffer and the lists built from it share a 4 MiB arena. No list has a separate size limit.

What is asked and not done is refused by name: a seccomp filter of the bundle's own, hooks, cgroup limits and
`cgroupsPath`, `linux.devices` and nonempty device rules, `sysctl`, `rootfsPropagation`, AppArmor profiles and SELinux
labels, `oomScoreAdj`, mounts with mapped owners, and joining a mount namespace.

## The floor

`config.json` is written by someone else, who may mean harm. So it asks, and the one who runs muk lends. A box may be
held to more than what follows, never to less.

- **Paths.** The root, and what a bind takes, lie in the bundle or were lent. Each is opened once, by the kernel's
  rule that nothing leads out of the directory it starts from (`openat2` with `RESOLVE_BENEATH`), and what was opened
  is what is mounted.
- **Namespaces.** Mount, PID, IPC, UTS and network namespaces are the box's own or were lent by path, and the first
  four are never the host's. It has a cgroup namespace. The host's network has to be lent, by its path.
- **Users.** A box can be only the host's users and groups that were lent. In a user namespace those are the ones its
  own map onto. Without one they are the ones it runs as, or all of them if it may change who it is. An ordinary user
  needs no `--ids`: the kernel lets it be only itself.
- **Privilege.** `no_new_privs` is always set. The box has the capabilities the bundle names. Without a user namespace
  it has none over the host itself: only those over its own files and processes, and over its network where that was
  made for it.
- **Devices.** Every mount is `nodev`, except a `/dev` muk made and a device lent by its own name. So neither a device
  file in an image nor one in a directory that was lent can be used. A box has at most 256 terminals.
- **Mounts.** Binds of what was lent, and new `proc`, `sysfs`, `tmpfs`, `devpts`, `mqueue` and cgroup file systems. A
  proc goes at `/proc` and a sysfs at `/sys`. No other kind is mounted.
- **The host's kernel.** In a box that can be the host's root, what `/proc` and `/sys` tell of the host is hidden and
  what changes it is read-only, whatever the bundle lists. If a path cannot be hidden, the box is not run.
- **System calls.** A seccomp filter refuses what no box needs of the host's kernel: modules, kexec, mounts, new
  namespaces, tracing, bpf, perf, keys, io_uring, and typing into the caller's terminal. Calls of another ABI, and calls
  newer than Linux 6.18, are answered as if the kernel did not have them. The table is in
  [`src/box/filter.h`](src/box/filter.h).
- **The machine's share.** A resource limit is at most muk's own. A box made in a lent cgroup is in it from its first
  instruction and cannot leave.

It does not hold three things: a crash is handed to the host's `kernel.core_pattern`; `sync` makes the host write out;
and a fault in the kernel is a fault in the kernel.

## Checks

Run from the repository's root. The first two do more as root, and the first compares with runc where it is installed.

```
sh ricebox/muk/test/box/runc.sh              the same bundles under muk and runc
sh ricebox/muk/test/box/hostile.sh           bundles that ask for what is the host's
sh ricebox/muk/test/config/corpus.sh         thousands of config.jsons, read by muk and by a separate model of it
node --test ricebox/muk/test/config/*.test.ts     the model alone
sh ricebox/muk/tool/bench.sh [MUK]...        how long one read of config.json and one box take
```

[`verification/guest/muk.sh`](../distribution/verification/guest/muk.sh) runs the first two inside a Sods machine.
