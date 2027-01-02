/* What a bundle's config.json asks for, read into `box`. No kernel call is made here, and nothing is allowed here
 * either: what a box may not be given is floor.h's. */
#pragma once
#include "../linux/abi.h"
#include "json.h"
#include "oci.h"

/* ---- A list, in the arena: as long as config.json makes it, so its one limit is the arena's. */

#define LIST(type) struct { type *at; u32 n; }
/* Its next element (not cleared). Its room doubles, from eight, whenever its length is a power of two. */
#define PUSH(list) ((list).at = room((list).at, (list).n, sizeof *(list).at), &(list).at[(list).n++])
static void *room(void *at, u32 n, u64 size) {
  /* Keep short lists in a single allocation. The growth test below
   * requires a power of two for this initial capacity. */
  enum { FIRST_LIST = 8 };
  _Static_assert(FIRST_LIST && !(FIRST_LIST & (FIRST_LIST - 1)), "list growth doubles");
  if (n && (n < FIRST_LIST || n & (n - 1))) return at;
  void *more = grab((n ? 2ull * n : FIRST_LIST) * size);
  memcpy(more, at, n * size);
  return more;
}

#define ID 0xfffffffeull /* the greatest a user or a group is (the one past it means none) */
enum { BOUNDING, EFFECTIVE, PERMITTED, INHERITABLE, AMBIENT, CAP_SETS };
enum { UIDS, GIDS, MAP_KINDS };
/* ---- Names. (Tables hold their text in place: a pointer in one would be something to relocate.) */

static const struct { char name[8], file[8]; u32 flag; } SPACES[] = { /* `file`: in /proc/PID/ns */
  {"mount", "mnt", CLONE_NEWNS}, {"cgroup", "cgroup", CLONE_NEWCGROUP}, {"uts", "uts", CLONE_NEWUTS},
  {"ipc", "ipc", CLONE_NEWIPC}, {"user", "user", CLONE_NEWUSER}, {"pid", "pid", CLONE_NEWPID},
  {"network", "net", CLONE_NEWNET}};
static const char CAP_KINDS[CAP_SETS][16] = {"bounding", "effective", "permitted", "inheritable", "ambient"};
static const char LIMITS[][16] = {"CPU", "FSIZE", "DATA", "STACK", "CORE", "RSS", "NPROC", "NOFILE", "MEMLOCK", "AS",
  "LOCKS", "SIGPENDING", "MSGQUEUE", "NICE", "RTPRIO", "RTTIME"};

struct mount {
  char *to, *type, *from, *data;
  u64 flags, clear, spread; /* what its options set, what they clear, how it spreads */
  int tree;                 /* what it takes of the host, held (box/source.h); -1: it is made new */
  u8 fresh;                 /* it goes under what was mounted just before: nothing is there to mount it on */
};
struct mapped { u64 in, out, n; };
struct limit { u32 what; u64 now, most; };
static struct {
  char *root, *cwd, *hostname, *domainname;
  LIST(char *) args; /* each ends with a 0 past its length, as execve takes it */
  LIST(char *) env;
  LIST(char *) hidden;
  LIST(char *) read_only_paths;
  LIST(struct mount) mounts;
  LIST(struct mapped) map[MAP_KINDS];
  LIST(u32) groups;
  struct { u32 flag; char *path; } joined[sizeof SPACES / sizeof *SPACES];
  struct limit limits[sizeof LIMITS / sizeof *LIMITS];
  u32 njoined, nlimits;
  u64 spaces; /* the namespaces made for it, as clone takes them */
  u64 caps[CAP_SETS];
  i64 umask; /* -1: as muk's */
  u32 uid, gid;
  u16 rows, columns;
  u8 terminal, read_only;
  /* What the floor concludes (floor.h). */
  u8 own_dev;   /* its /dev is its own: muk makes what is in it */
  u8 user;      /* it is in a user namespace, made or joined */
  u8 host_root; /* it can be the host's root: in no user namespace of its own, or one that maps onto it */
} box;

/* Each capability, by its number, and what it is over: the box's own files and processes, its own network, or the host. */
enum { OVER_OWN, OVER_NETWORK, OVER_HOST };
static const struct { char name[23]; u8 over; } CAPS[] = {
  {"CHOWN", OVER_OWN}, {"DAC_OVERRIDE", OVER_OWN}, {"DAC_READ_SEARCH", OVER_OWN}, {"FOWNER", OVER_OWN},
  {"FSETID", OVER_OWN}, {"KILL", OVER_OWN}, {"SETGID", OVER_OWN}, {"SETUID", OVER_OWN}, {"SETPCAP", OVER_OWN},
  {"LINUX_IMMUTABLE", OVER_HOST}, {"NET_BIND_SERVICE", OVER_OWN}, {"NET_BROADCAST", OVER_NETWORK},
  {"NET_ADMIN", OVER_NETWORK}, {"NET_RAW", OVER_NETWORK}, {"IPC_LOCK", OVER_HOST}, {"IPC_OWNER", OVER_OWN},
  {"SYS_MODULE", OVER_HOST}, {"SYS_RAWIO", OVER_HOST}, {"SYS_CHROOT", OVER_OWN}, {"SYS_PTRACE", OVER_HOST},
  {"SYS_PACCT", OVER_HOST}, {"SYS_ADMIN", OVER_HOST}, {"SYS_BOOT", OVER_HOST}, {"SYS_NICE", OVER_HOST},
  {"SYS_RESOURCE", OVER_HOST}, {"SYS_TIME", OVER_HOST}, {"SYS_TTY_CONFIG", OVER_HOST}, {"MKNOD", OVER_HOST},
  {"LEASE", OVER_OWN}, {"AUDIT_WRITE", OVER_OWN}, {"AUDIT_CONTROL", OVER_HOST}, {"SETFCAP", OVER_OWN},
  {"MAC_OVERRIDE", OVER_HOST}, {"MAC_ADMIN", OVER_HOST}, {"SYSLOG", OVER_HOST}, {"WAKE_ALARM", OVER_HOST},
  {"BLOCK_SUSPEND", OVER_HOST}, {"AUDIT_READ", OVER_HOST}, {"PERFMON", OVER_HOST}, {"BPF", OVER_HOST},
  {"CHECKPOINT_RESTORE", OVER_HOST}};
enum { CAP_SETGID = 6, CAP_SETUID = 7 };
static const struct { char name[16]; u32 set, clear; } OPTIONS[] = {
  {"nosuid", MS_NOSUID, 0}, {"suid", 0, MS_NOSUID}, {"noexec", MS_NOEXEC, 0}, {"exec", 0, MS_NOEXEC},
  {"nodev", MS_NODEV, 0}, {"dev", 0, MS_NODEV}, {"ro", MS_RDONLY, 0}, {"rw", 0, MS_RDONLY},
  {"relatime", MS_RELATIME, 0}, {"norelatime", 0, MS_RELATIME}, {"strictatime", MS_STRICTATIME, 0},
  {"nostrictatime", 0, MS_STRICTATIME}, {"noatime", MS_NOATIME, 0}, {"atime", 0, MS_NOATIME},
  {"nodiratime", MS_NODIRATIME, 0}, {"diratime", 0, MS_NODIRATIME}, {"sync", MS_SYNCHRONOUS, 0},
  {"async", 0, MS_SYNCHRONOUS}, {"dirsync", MS_DIRSYNC, 0}, {"nosymfollow", MS_NOSYMFOLLOW, 0},
  {"symfollow", 0, MS_NOSYMFOLLOW}, {"lazytime", MS_LAZYTIME, 0}, {"nolazytime", 0, MS_LAZYTIME}, {"defaults", 0, 0},
  {"bind", MS_BIND, 0}, {"rbind", MS_BIND | MS_REC, 0},
  {"private", MS_PRIVATE, 0}, {"rprivate", MS_PRIVATE | MS_REC, 0}, {"slave", MS_SLAVE, 0},
  {"rslave", MS_SLAVE | MS_REC, 0}, {"shared", MS_SHARED, 0}, {"rshared", MS_SHARED | MS_REC, 0},
  {"unbindable", MS_UNBINDABLE, 0}, {"runbindable", MS_UNBINDABLE | MS_REC, 0}};

/* The row of a table whose name this is, or -1. (A run asks for some fifty names: a loop over them is lost in the
 * thousand times longer the kernel takes to make a box.) */
#define ROW(table, name) row((const char *)(table), sizeof (table)[0], sizeof (table) / sizeof (table)[0], name)
static int row(const char *names, u64 width, u64 count, const char *name) {
  for (u64 i = 0; i < count; i++)
    if (same(names + i * width, name)) return (int)i;
  return -1;
}
/* The number a name with a prefix stands for (CAP_KILL, RLIMIT_CPU). */
#define NUMBER(table, prefix, name) ({ \
  const char *whole_ = name, *bare_ = after(whole_, prefix); \
  int row_ = bare_ ? ROW(table, bare_) : -1; \
  if (row_ < 0) fail("config.json: no such name: ", whole_); \
  (u32)row_; })

/* ---- Its objects, each by its own function. A member given twice is the second one, as every reader of JSON has it, so
 * each list is begun again. */

#define IS(name) same(k, name)
#define STRINGS(list) do { (list).n = 0; ARRAY { char *s_ = string(); *PUSH(list) = s_; } } while (0)
#define END_WITH_0(list) (*PUSH(list) = 0, (list).n--)

static void read_user(void) {
  char *k;
  OBJECT(k) {
    if (IS("uid")) box.uid = (u32)natural(ID);
    else if (IS("gid")) box.gid = (u32)natural(ID);
    else if (IS("umask")) box.umask = (i64)natural(0777);
    else if (IS("additionalGids")) {
      box.groups.n = 0;
      ARRAY { u32 gid = (u32)natural(ID); *PUSH(box.groups) = gid; }
    } else if (IS("username")) skip(); /* another system's */
    else other("process.user.", k, OCI_FIELDS_USER);
  }
}
static void read_capabilities(void) {
  char *k;
  for (int kind = 0; kind < CAP_SETS; kind++) box.caps[kind] = 0;
  OBJECT(k) {
    int kind = ROW(CAP_KINDS, k);
    if (kind < 0) { other("process.capabilities.", k, OCI_FIELDS_CAPABILITIES); continue; }
    box.caps[kind] = 0;
    ARRAY box.caps[kind] |= 1ull << NUMBER(CAPS, "CAP_", string());
  }
}
static void read_limits(void) {
  char *k;
  box.nlimits = 0;
  ARRAY {
    struct limit limit = {~0u, 0, 0};
    OBJECT(k) {
      if (IS("type")) limit.what = NUMBER(LIMITS, "RLIMIT_", string());
      else if (IS("soft")) limit.now = natural(~0ull);
      else if (IS("hard")) limit.most = natural(~0ull);
      else other("process.rlimits.", k, OCI_FIELDS_RLIMIT);
    }
    if (limit.what == ~0u) bad("process.rlimits: a limit does not say which it is");
    /* OCI: each kind at most once, even where the two agree. (So there are no more than there are kinds.) */
    for (u32 i = 0; i < box.nlimits; i++)
      if (box.limits[i].what == limit.what) bad("process.rlimits: one kind is there twice");
    box.limits[box.nlimits++] = limit;
  }
}
/* consoleSize is nothing without a terminal, which may be asked for after it: where it is, is left in *size. */
static void read_process(u8 **size) {
  char *k;
  OBJECT(k) {
    if (IS("args")) { STRINGS(box.args); END_WITH_0(box.args); }
    else if (IS("env")) { STRINGS(box.env); END_WITH_0(box.env); }
    else if (IS("cwd")) box.cwd = string();
    else if (IS("noNewPrivileges")) boolean(); /* it gains none, asked or not */
    else if (IS("terminal")) box.terminal = boolean();
    else if (IS("consoleSize")) *size = at, skip();
    else if (IS("user")) read_user();
    else if (IS("capabilities")) read_capabilities();
    else if (IS("rlimits")) read_limits();
    else other("process.", k, OCI_FIELDS_PROCESS);
  }
}
static void read_console_size(void) {
  char *k;
  OBJECT(k) {
    if (IS("height")) box.rows = (u16)natural(65535);
    else if (IS("width")) box.columns = (u16)natural(65535);
    else other("process.consoleSize.", k, OCI_FIELDS_CONSOLE);
  }
}
static void read_root(void) {
  char *k;
  OBJECT(k) {
    if (IS("path")) box.root = string();
    else if (IS("readonly")) box.read_only = boolean();
    else other("root.", k, OCI_FIELDS_ROOT);
  }
}

/* A mount's options: the kernel's flags, how it spreads, and the rest, which are the file system's own: put together
 * again with commas between. */
static void read_options(struct mount *m) {
  LIST(char *) rest = {0, 0};
  u64 bytes = 0;
  ARRAY {
    char *o = string();
    int i = ROW(OPTIONS, o);
    if (i < 0) *PUSH(rest) = o, bytes += slen(o) + 1;
    else if (OPTIONS[i].set & MS_SPREAD) m->spread = OPTIONS[i].set;
    else {
      m->flags = (m->flags & ~(u64)OPTIONS[i].clear) | OPTIONS[i].set;
      m->clear = (m->clear & ~(u64)OPTIONS[i].set) | OPTIONS[i].clear;
    }
  }
  if (!rest.n) return;
  char *to = m->data = (char *)grab(bytes);
  for (u32 i = 0; i < rest.n; i++) *(to = append(to, rest.at[i])) = ',', to++;
  to[-1] = 0;
}
static void read_mounts(void) {
  char *k;
  box.mounts.n = 0;
  ARRAY {
    struct mount m = {.tree = -1};
    OBJECT(k) {
      if (IS("destination")) m.to = string();
      else if (IS("type")) m.type = string();
      else if (IS("source")) m.from = string();
      else if (IS("options")) read_options(&m);
      else other("mounts.", k, OCI_FIELDS_MOUNT);
    }
    if (!m.to || m.to[0] != '/') bad("a mount's destination is not a path from the root");
    if (m.type && same(m.type, "bind")) m.flags |= MS_BIND;
    if (m.flags & MS_BIND) m.type = 0; /* a bind is one whatever kind it says it is: nothing after this takes it for another */
    /* What is mounted in a box is what was lent (a bind), or one of the kinds that are a box's own, made new for it.
     * No other: not a disk, not the kernel's own tables (debugfs, tracefs, securityfs, bpf, binfmt_misc), not devtmpfs
     * with every device of the host's. And proc and sysfs only where the floor hides what they tell of the host. */
    if (!(m.flags & MS_BIND)) {
      static const char kinds[] = "proc\0sysfs\0tmpfs\0devpts\0mqueue\0cgroup\0cgroup2\0";
      if (!m.type || !listed(kinds, m.type)) fail("config.json: mounts: no such kind is mounted in a box: ", m.type ? m.type : "(none is said)");
      if (same(m.type, "cgroup2")) m.type[6] = 0;
      if ((same(m.type, "proc") && !same(m.to, "/proc")) || (same(m.type, "sysfs") && !same(m.to, "/sys")))
        bad("mounts: a proc is mounted at /proc and a sysfs at /sys, nowhere else");
    }
    for (u32 i = 0; i < box.mounts.n; i++) {
      const struct mount *under = &box.mounts.at[i];
      const char *rest = under->type && same(under->type, "tmpfs") ? after(m.to, under->to) : 0;
      m.fresh |= rest && *rest == '/';
    }
    *PUSH(box.mounts) = m;
  }
}

static void read_namespaces(void) {
  char *k;
  box.spaces = 0, box.njoined = 0;
  u32 seen = 0;
  ARRAY {
    int kind = -1;
    char *path = 0;
    OBJECT(k) {
      if (IS("type")) {
        char *name = string();
        if ((kind = ROW(SPACES, name)) < 0) fail("config.json: no such namespace is made here: ", name);
      } else if (IS("path")) path = string();
      else other("linux.namespaces.", k, OCI_FIELDS_NAMESPACE);
    }
    if (kind < 0) bad("a namespace has no type");
    u32 flag = SPACES[kind].flag;
    if (seen & flag) bad("linux.namespaces: one kind is there twice");
    seen |= flag;
    if (!path || !*path) box.spaces |= flag;
    else if (flag == CLONE_NEWNS) bad("a mount namespace is not joined yet");
    else box.joined[box.njoined].flag = flag, box.joined[box.njoined++].path = path;
  }
}
static void read_map(int which, const char *scope) {
  char *k;
  box.map[which].n = 0;
  ARRAY {
    struct mapped m = {0, 0, 0};
    OBJECT(k) {
      if (IS("containerID")) m.in = natural(ID);
      else if (IS("hostID")) m.out = natural(ID);
      else if (IS("size")) m.n = natural(ID + 1);
      else other(scope, k, OCI_FIELDS_ID_MAPPING);
    }
    *PUSH(box.map[which]) = m;
  }
}
static void read_resources(void) {
  char *k;
  OBJECT(k) {
    if (IS("devices")) { ARRAY bad("linux.resources.devices: device rules are not enforced here"); }
    else other("linux.resources.", k, OCI_FIELDS_RESOURCES);
  }
}
static void read_linux(void) {
  char *k;
  OBJECT(k) {
    if (IS("namespaces")) read_namespaces();
    else if (IS("uidMappings")) read_map(UIDS, "linux.uidMappings.");
    else if (IS("gidMappings")) read_map(GIDS, "linux.gidMappings.");
    else if (IS("maskedPaths")) STRINGS(box.hidden);
    else if (IS("readonlyPaths")) STRINGS(box.read_only_paths);
    else if (IS("resources")) read_resources();
    else other("linux.", k, OCI_FIELDS_LINUX);
  }
}

static void read_version(void) {
  char *v = string();
  int fits = v[0] == '1' && v[1] == '.' && v[2] >= '0' && v[2] <= '2' && v[3] == '.' && (v[4] != '0' || !v[5]);
  char *patch = v + 4;
  for (; fits && *patch >= '0' && *patch <= '9'; patch++) {}
  if (!fits || patch == v + 4 || *patch) bad("ociVersion: supported versions are 1.0.x through 1.2.x");
}
static void read_hooks(void) {
  char *k;
  OBJECT(k) {
    if (listed(OCI_FIELDS_HOOKS, k)) { ARRAY bad("hooks: none is run yet"); }
    else other("hooks.", k, OCI_FIELDS_HOOKS);
  }
}
/* The whole of `text` (`n` bytes and a NUL). */
static void read_config(u8 *text, u64 n) {
  char *k, *k2;
  u8 *console_size = 0;
  int version = 0;
  at = text, box.umask = -1;
  OBJECT(k) {
    if (IS("ociVersion")) read_version(), version = 1;
    else if (IS("annotations")) { OBJECT(k2) string(); }
    else if (IS("process")) read_process(&console_size);
    else if (IS("root")) read_root();
    else if (IS("hostname")) box.hostname = string();
    else if (IS("domainname")) box.domainname = string();
    else if (IS("mounts")) read_mounts();
    else if (IS("linux")) read_linux();
    else if (IS("hooks")) read_hooks();
    else if (IS("solaris") || IS("windows") || IS("vm") || IS("zos")) skip(); /* other systems */
    else other("", k, OCI_FIELDS_SPEC);
  }
  peek();
  if (at != text + n) bad("something follows it");
  if (!version) bad("ociVersion: a supported version is required");
  if (box.terminal && console_size) at = console_size, read_console_size();
  if (!box.args.n) bad("process.args: nothing to run");
  if (!box.cwd || box.cwd[0] != '/') bad("process.cwd: where it runs, a path from the root");
}
