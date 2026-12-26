/* Every member OCI names in the objects muk reads, and what is done with one muk does not act on. Pinned to v1.2.1:
 * https://github.com/opencontainers/runtime-spec/tree/v1.2.1/schema (the JSON tags of the specs-go structs).
 * A name in these lists is not a claim that muk does it. */
#pragma once
#include "json.h"

#define OCI_FIELDS_SPEC \
  "annotations\0" "domainname\0" "hooks\0" "hostname\0" \
  "linux\0" "mounts\0" "ociVersion\0" "process\0" \
  "root\0" "solaris\0" "vm\0" "windows\0" \
  "zos\0"
#define OCI_FIELDS_PROCESS \
  "apparmorProfile\0" "args\0" "capabilities\0" "commandLine\0" \
  "consoleSize\0" "cwd\0" "env\0" "execCPUAffinity\0" \
  "ioPriority\0" "noNewPrivileges\0" "oomScoreAdj\0" "rlimits\0" \
  "scheduler\0" "selinuxLabel\0" "terminal\0" "user\0"
#define OCI_FIELDS_CONSOLE \
  "height\0" "width\0"
#define OCI_FIELDS_USER \
  "additionalGids\0" "gid\0" "uid\0" "umask\0" \
  "username\0"
#define OCI_FIELDS_CAPABILITIES \
  "ambient\0" "bounding\0" "effective\0" "inheritable\0" \
  "permitted\0"
#define OCI_FIELDS_RLIMIT \
  "hard\0" "soft\0" "type\0"
#define OCI_FIELDS_ROOT \
  "path\0" "readonly\0"
#define OCI_FIELDS_MOUNT \
  "destination\0" "gidMappings\0" "options\0" "source\0" \
  "type\0" "uidMappings\0"
#define OCI_FIELDS_LINUX \
  "cgroupsPath\0" "devices\0" "gidMappings\0" "intelRdt\0" \
  "maskedPaths\0" "mountLabel\0" "namespaces\0" "personality\0" \
  "readonlyPaths\0" "resources\0" "rootfsPropagation\0" "seccomp\0" \
  "sysctl\0" "timeOffsets\0" "uidMappings\0"
#define OCI_FIELDS_NAMESPACE \
  "path\0" "type\0"
#define OCI_FIELDS_ID_MAPPING \
  "containerID\0" "hostID\0" "size\0"
#define OCI_FIELDS_RESOURCES \
  "blockIO\0" "cpu\0" "devices\0" "hugepageLimits\0" \
  "memory\0" "network\0" "pids\0" "rdma\0" \
  "unified\0"
#define OCI_FIELDS_HOOKS \
  "createContainer\0" "createRuntime\0" "poststart\0" "poststop\0" \
  "prestart\0" "startContainer\0"

/* Whether `key` is one of `fields`, letter for letter. */
static int listed(const char *fields, const char *key) {
  for (; *fields; fields += slen(fields) + 1)
    if (same(fields, key)) return 1;
  return 0;
}
/* What it asks that is not done here: said, and the box not run without it. */
__attribute__((noreturn, cold)) static void undone(const char *scope, const char *key) {
  char what[256], *to = append(what, scope);
  while (*key && to < what + sizeof what - 1) *to++ = *key++;
  *to = 0;
  fail("config.json: it asks what is not done here: ", what);
}
static u32 small(u32 c) { return c - 'A' < 26u ? c + ('a' - 'A') : c; }
/* Whether `key` is `field` to a reader that ignores case, as Go's JSON decoder (runc's) does. Two letters that are not
 * ASCII fold onto one that is: U+017F onto s, U+212A onto k. */
static int alias(const char *field, const char *key) {
  for (const u8 *k = (const u8 *)key;; field++) {
    u32 c = *k ? *k++ : 0;
    if (c == 0xc5 && k[0] == 0xbf) c = 's', k++;
    else if (c == 0xe2 && k[0] == 0x84 && k[1] == 0xaa) c = 'k', k += 2;
    if (small(c) != small((u8)*field)) return 0;
    if (!*field) return 1;
  }
}
/* A member muk does not act on. One OCI does not name is an extension, and passed over. One it names, however it is
 * spelled, asks for something: it is refused, not dropped in silence. */
static void other(const char *scope, const char *key, const char *fields) {
  for (; *fields; fields += slen(fields) + 1)
    if (alias(fields, key)) undone(scope, key);
  skip();
}
