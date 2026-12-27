/* The floor: what every box has, whatever its config.json says. It is written by someone else, on a machine many share,
 * who may mean harm: so it may ask for more than this and never for less, and what is the host's is a box's only by
 * being lent by the one who runs muk. Each rule here refuses what was asked, or adds what was not. (The rest of the
 * floor is held where it is made: the paths lent, box/lent.h; no device by a bind, box/source.h; the filter, box/filter.h.) */
#pragma once
#include "config.h"

/* An address the compiler cannot see is one. Addresses it knows, stored side by side, it may keep as one constant (GCC
 * 14 does), and a constant that holds addresses is something to relocate, which this program has no one to do. */
static inline char *held(const char *s) {
  __asm__("" : "+r"(s));
  return (char *)s;
}

/* Its namespaces: each its own or another box's, so what it names, sees and signals is never the host's. */
static void floor_namespaces(void) {
  if (!(box.spaces & CLONE_NEWNS)) bad("linux.namespaces: a box has a mount namespace of its own");
  if (box.spaces & CLONE_NEWUSER && (!box.map[UIDS].n || !box.map[GIDS].n)) bad("a user namespace has uidMappings and gidMappings");
  u64 in = box.spaces;
  for (u32 i = 0; i < box.njoined; i++) in |= box.joined[i].flag;
  if (~in & (CLONE_NEWPID | CLONE_NEWIPC | CLONE_NEWUTS))
    bad("linux.namespaces: a box has pid, ipc and uts namespaces of its own (or another box's): the host's are never its");
  if (!(in & CLONE_NEWNET))
    bad("linux.namespaces: a box has a network namespace of its own, or one lent it by its path (--lend): the host's is not its for saying nothing");
  if (!(in & CLONE_NEWCGROUP)) box.spaces |= CLONE_NEWCGROUP;
  box.user = (in & CLONE_NEWUSER) != 0;
}

/* Who it is on the host: each of the host's users and groups it can be is one lent. In a user namespace of its own,
 * those its own are mapped onto; in none, the ones it runs as, or every one where it may change who it is. (A user
 * namespace joined is another box's, lent by its path.) */
static void floor_users(u64 first, u64 last) {
  static const char not_lent[] = "it would be one of the host's users or groups that was not lent (--ids)";
  box.host_root = !(box.spaces & CLONE_NEWUSER);
  if (box.spaces & CLONE_NEWUSER) {
    for (int which = UIDS; which <= GIDS; which++)
      for (u32 i = 0; i < box.map[which].n; i++) {
        const struct mapped *m = &box.map[which].at[i];
        if (!m->n || m->out < first || m->out + m->n - 1 > last) bad(not_lent);
        box.host_root |= which == UIDS && !m->out;
      }
  } else if (!box.user) {
    u64 caps = box.caps[BOUNDING] | box.caps[EFFECTIVE] | box.caps[PERMITTED] | box.caps[INHERITABLE] | box.caps[AMBIENT];
    if (caps & (1ull << CAP_SETUID | 1ull << CAP_SETGID) && (first || last < ID)) bad(not_lent);
    if (box.uid < first || box.uid > last || box.gid < first || box.gid > last) bad(not_lent);
    for (u32 i = 0; i < box.groups.n; i++)
      if (box.groups.at[i] < first || box.groups.at[i] > last) bad(not_lent);
  }
}

/* What it may do, outside a user namespace, is done to the host. So it has there, at most, what is over its own files
 * and processes and, in a network namespace made for it, over its own network. What is over the host itself is a box's
 * only in a user namespace, where it is over that namespace's things alone. */
static void floor_capabilities(void) {
  if (box.user) return;
  u8 most = box.spaces & CLONE_NEWNET ? OVER_NETWORK : OVER_OWN;
  for (u32 cap = 0; cap < sizeof CAPS / sizeof CAPS[0]; cap++)
    for (int kind = 0; kind < CAP_SETS; kind++)
      if (box.caps[kind] >> cap & 1 && CAPS[cap].over > most)
        fail("config.json: process.capabilities: one over the host itself, a box's only in a user namespace: CAP_", CAPS[cap].name);
}

/* A per-box cap on the host's shared terminal pool. Compare against
 * the same decimal value we append. Linux takes the last max option. */
#define PTY_LIMIT 256
#define PTY_OPTION_TEXT(n) "max=" #n
#define PTY_OPTION(n) PTY_OPTION_TEXT(n)
static char *terminals(char *options) {
  static const char most[] = PTY_OPTION(PTY_LIMIT);
  int fits = 0;
  if (!options) return held(most);
  for (char *o = options;;) {
    char *n = after(o, "max=");
    if (n) fits = number(&n, PTY_LIMIT) >= 0 && (!*n || *n == ',');
    while (*o && *o != ',') o++;
    if (!*o++) break;
  }
  if (fits) return options;
  char *more = (char *)grab(slen(options) + sizeof most + 1);
  *append(append(append(more, options), ","), most) = 0;
  return more;
}
#undef PTY_OPTION
#undef PTY_OPTION_TEXT
/* No file of a mount is a device, but in the /dev that is the box's own (what muk makes there) and among its terminals.
 * One that can be the host's root reads a /sys and its cgroups, and writes neither. */
static void floor_mounts(void) {
  box.own_dev = 1;
  int dev = 0;
  for (u32 i = 0; i < box.mounts.n; i++)
    if (same(box.mounts.at[i].to, "/dev")) dev = 1, box.own_dev &= !(box.mounts.at[i].flags & MS_BIND);
  if (!dev) { /* first: what is mounted under it comes after it */
    PUSH(box.mounts);
    for (u32 i = box.mounts.n - 1; i; i--) {
      box.mounts.at[i] = box.mounts.at[i - 1];
      box.mounts.at[i].fresh |= after(box.mounts.at[i].to, "/dev/") != 0;
    }
    box.mounts.at[0] = (struct mount){.to = held("/dev"), .type = held("tmpfs"), .data = held("mode=755,size=65536k"),
                                      .flags = MS_NOSUID | MS_STRICTATIME, .tree = -1};
  }
  for (u32 i = 0; i < box.mounts.n; i++) {
    struct mount *m = &box.mounts.at[i];
    if (m->flags & MS_BIND) continue; /* (box/source.h, which sees what it takes) */
    int terminal = same(m->type, "devpts"), groups = same(m->type, "cgroup");
    if (!terminal && !(box.own_dev && same(m->to, "/dev") && same(m->type, "tmpfs"))) m->flags |= MS_NODEV;
    if (box.host_root && (groups || same(m->type, "sysfs"))) m->flags |= MS_RDONLY;
    if (groups) m->data = 0;
    if (terminal) m->data = terminals(m->data);
  }
}

/* What of /proc and /sys tells of the host is hidden, and what changes it is read-only (as every runtime's defaults
 * have them), to one who can be root there: whether config.json lists them or not. */
static int among(char **paths, u32 n, const char *path) {
  while (n--) if (same(paths[n], path)) return 1;
  return 0;
}
static void hide(const char *path) {
  if (!among(box.hidden.at, box.hidden.n, path)) *PUSH(box.hidden) = (char *)path;
}
static void floor_paths(void) {
  static const char hidden[] = "/proc/acpi\0/proc/asound\0/proc/kcore\0/proc/keys\0/proc/latency_stats\0/proc/timer_list\0"
    "/proc/timer_stats\0/proc/sched_debug\0/proc/scsi\0/proc/interrupts\0";
  static const char read_only[] = "/proc/bus\0/proc/fs\0/proc/irq\0/proc/sys\0/proc/sysrq-trigger\0";
  static const char hidden_sys[] = "/sys/firmware\0/sys/devices/virtual/powercap\0";
  if (!box.host_root) return;
  int proc = 0, sys = 0;
  for (u32 i = 0; i < box.mounts.n; i++)
    proc |= same(box.mounts.at[i].to, "/proc"), sys |= same(box.mounts.at[i].to, "/sys");
  if (proc) {
    for (const char *p = hidden; *p; p += slen(p) + 1) hide(p);
    for (const char *p = read_only; *p; p += slen(p) + 1)
      if (!among(box.read_only_paths.at, box.read_only_paths.n, p) && !among(box.hidden.at, box.hidden.n, p))
        *PUSH(box.read_only_paths) = (char *)p;
  }
  if (sys) for (const char *p = hidden_sys; *p; p += slen(p) + 1) hide(p);
}

/* `first` to `last`: the host's users and groups lent. */
static void hold_floor(u64 first, u64 last) {
  floor_namespaces();
  floor_users(first, last);
  floor_capabilities();
  floor_mounts();
  floor_paths();
}
