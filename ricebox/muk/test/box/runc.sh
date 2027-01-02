#!/bin/sh
# muk, checked beside runc: the same bundles run by both, and what the box says of itself (probe.c) the same, line
# for line; then what muk refuses, and how it ends.
#
#   sh ricebox/muk/test/box/runc.sh [MUK]     MUK: the program (as toolchain/build.sh makes it; made here when not given)
#
# It makes namespaces, so it is run by root (or by one who may make a user namespace: the bundles that need root are
# then left out). Where runc is not installed, the boxes are still run, and what they say is checked against what a
# box must say.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d)
trap 'kill ${holder:-} 2> /dev/null || :; [ -n "${KEEP:-}" ] || rm -rf "$t"' EXIT; [ -z "${KEEP:-}" ] || echo "# kept: $t"
if [ "$#" -ge 1 ]; then
  muk=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
else
  sh "$here/../../../toolchain/build.sh" "$here/../../src/muk.c" "$t/muk"; muk=$t/muk
  # An actual Linux PID namespace, independently of the portable prebuilt-Muk corpus.
  sh "$here/../../../toolchain/build.sh" "$here/parent.c" "$t/parent"
  if [ "$(id -u)" = 0 ]; then timeout -k 2 20 "$t/parent"
  else timeout -k 2 20 unshare -Ur "$t/parent"; fi
fi
sh "$here/../../../toolchain/build.sh" "$here/probe.c" "$t/probe"
sh "$here/../../../toolchain/build.sh" "$here/console.c" "$t/taker"
sh "$here/path.sh" "$muk" "$t/probe"
# What the one who runs muk lends (as runc is given all there is by being run): this script's own directory, and,
# by root, every user of the host's. (What a box has with nothing lent is hostile.sh's.)
lends="--lend $t"; [ "$(id -u)" != 0 ] || lends="$lends --ids 0-4294967294"
n=0
no() { printf 'not ok %d: %s\n' "$n" "$*" >&2; exit 1; }

# A bundle: its root holds the probe alone; config.json is $1's (a file of this script's making), the root's path put in.
bundle() { # bundle NAME: $t/NAME/config.json from stdin
  mkdir -p "$t/$1/rootfs"
  cp "$t/probe" "$t/$1/rootfs/probe"
  cat > "$t/$1/config.json"
  cp -R "$t/$1" "$t/$1.for-runc"
}
run_muk() { # run_muk NAME STATUS
  st=0; (cd "$t/$1" && "$muk" run $lends -b . "muk$n") > "$t/$1.muk" 2> "$t/$1.muk.err" || st=$?
  [ "$st" = "$2" ] || no "$1: muk ended $st, not $2: $(cat "$t/$1.muk.err")"
  [ -s "$t/$1.muk" ] || no "$1: the box said nothing"
  grep -q '^mount / [a-z,]*nodev' "$t/$1.muk" || no "$1: the root is not mounted nodev"
  grep -qx 'Seccomp:	2' "$t/$1.muk" || no "$1: the box has no filter"
}
run_runc() { # run_runc NAME STATUS
  # The bundle is a separate copy, so it does not contain files made by Muk.
  st=0; (cd "$t/$1.for-runc" && runc --root "$t/state" run -b . "runc$n") > "$t/$1.runc" 2> "$t/$1.runc.err" || st=$?
  [ "$st" = "$2" ] || no "$1: runc ended $st, not $2: $(cat "$t/$1.runc.err")"
  [ -s "$t/$1.runc" ] || no "$1: runc's box said nothing"
}
# Both run it; what the box says, sorted (mounts are listed in the order they were made, which is not what is checked).
both() { # both NAME STATUS
  n=$((n + 1))
  run_muk "$1" "$2"
  if command -v runc > /dev/null; then
    run_runc "$1" "$2"
    # (no file of a mount a device, a box's terminals so many, and the filter are the floor, which runc has not:
    # said of muk's alone, and left out of what is compared)
    sed '/^mount /s/nodev,//; /^Seccomp:/d' "$t/$1.muk" | sort > "$t/$1.a"; sed '/^mount /s/nodev,//; /^Seccomp:/d' "$t/$1.runc" | sort > "$t/$1.b"
    cmp -s "$t/$1.a" "$t/$1.b" || { diff "$t/$1.a" "$t/$1.b" | head -20 >&2; no "$1: muk (<) and runc (>) differ"; }
  fi
}
same_output() { # same_output BASE VARIANT STATUS
  for runner in muk runc; do
    if [ "$runner" = runc ] && ! command -v runc > /dev/null; then continue; fi
    n=$((n + 1)); "run_$runner" "$1" "$3"
    n=$((n + 1)); "run_$runner" "$2" "$3"
    cmp -s "$t/$1.$runner" "$t/$2.$runner" || {
      diff "$t/$1.$runner" "$t/$2.$runner" | head -20 >&2
      no "$2: adding metadata changed $runner guest output"
    }
  done
}
# The floor, as config.json says it: what runc is told so that the two are told the same (muk gives it unasked).
dev='{"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]}'
hidden='"maskedPaths": ["/proc/acpi", "/proc/asound", "/proc/kcore", "/proc/keys", "/proc/latency_stats", "/proc/timer_list", "/proc/timer_stats", "/proc/sched_debug", "/proc/scsi", "/proc/interrupts"], "readonlyPaths": ["/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger"]'
has() { # has NAME LINE: the box under muk said LINE
  n=$((n + 1))
  grep -qxF -- "$2" "$t/$1.muk" || no "$1: the box did not say: $2"
}
begins() { # begins NAME WORDS: the box under muk said a line that begins WORDS
  n=$((n + 1))
  grep -q -- "^$2" "$t/$1.muk" || no "$1: the box said no line beginning: $2"
}
refuses() { # refuses NAME WORDS: muk does not run it, and says WORDS
  n=$((n + 1))
  st=0; (cd "$t/$1" && "$muk" run $lends -b . x) > "$t/$1.out" 2> "$t/$1.err" || st=$?
  [ "$st" = 1 ] || no "$1: muk ended $st, not 1"
  [ ! -s "$t/$1.out" ] || no "$1: something ran"
  grep -qF -- "$2" "$t/$1.err" || no "$1: muk said: $(cat "$t/$1.err")"
}

if [ "$(id -u)" = 0 ]; then
# As root: every kind of namespace but the user's, the mounts a box has, some of /proc hidden and some read-only, a
# root not written to, three capabilities, a limit.
bundle plain <<'JSON'
{"ociVersion": "1.0.2",
 "process": {"terminal": false, "user": {"uid": 0, "gid": 0}, "args": ["/probe", "a b", "é\n"],
  "env": ["PATH=/usr/bin:/bin", "TERM=xterm", "A=\"q\" \\ /"], "cwd": "/",
  "capabilities": {"bounding": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"], "effective": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"],
   "permitted": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"]},
  "rlimits": [{"type": "RLIMIT_NOFILE", "hard": 2048, "soft": 512}], "noNewPrivileges": true},
 "root": {"path": "rootfs", "readonly": true}, "hostname": "box", "domainname": "there",
 "mounts": [
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620", "gid=5"]},
  {"destination": "/dev/shm", "type": "tmpfs", "source": "shm", "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=65536k"]},
  {"destination": "/dev/mqueue", "type": "mqueue", "source": "mqueue", "options": ["nosuid", "noexec", "nodev"]},
  {"destination": "/sys", "type": "sysfs", "source": "sysfs", "options": ["nosuid", "noexec", "nodev", "ro"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}],
  "resources": {"devices": []},
  "maskedPaths": ["/proc/acpi", "/proc/asound", "/proc/kcore", "/proc/keys", "/proc/latency_stats", "/proc/timer_list", "/proc/timer_stats",
   "/proc/sched_debug", "/proc/scsi", "/proc/interrupts", "/proc/no-such", "/sys/firmware", "/sys/devices/virtual/powercap"],
  "readonlyPaths": ["/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger", "/proc/no-such"]}}
JSON
both plain 0
has plain 'uid 0 gid 0 groups 0 pid 1'
has plain 'host box domain there'
has plain 'lo up'
has plain 'arg a b'
has plain 'env A="q" \ /'
has plain 'CapEff:	0000000020000420'
has plain 'CapBnd:	0000000020000420'
has plain 'NoNewPrivs:	1'
has plain 'nofile 512 2048'
begins plain 'mount / ro,'
has plain 'mount /proc/sys ro,relatime proc'
has plain '/dev/null 20666 1:3'
has plain '/dev/tty 20666 5:0'
has plain '/dev/ptmx 120777 -> pts/ptmx'
has plain '/dev/stderr 120777 -> /proc/self/fd/2'
has plain 'write in / 30'

# One who is not root, with groups, where it is told to be, with what the host has bound in: a directory read-only, a
# file where there was none; and how it ends is how muk ends.
mkdir -p "$t/given" && echo given > "$t/given/file"
bundle other <<JSON
{"ociVersion": "1.0.2",
 "process": {"user": {"uid": 1000, "gid": 1000, "additionalGids": [5, 6], "umask": 63}, "args": ["probe", "seven"], "cwd": "/given",
  "env": ["PATH=/nowhere:/"], "capabilities": {}, "noNewPrivileges": true},
 "root": {"path": "rootfs"},
 "mounts": [
  $dev,
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/tmp", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "nodev", "mode=1777"]},
  {"destination": "/given", "type": "bind", "source": "$t/given", "options": ["rbind", "ro", "nosuid"]},
  {"destination": "/etc/a/file", "type": "bind", "source": "$t/given/file", "options": ["bind"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}], $hidden}}
JSON
both other 7
has other 'uid 1000 gid 1000 groups 2 pid 1'
has other 'cwd /given'
has other 'arg seven'
has other 'env HOME=/'
has other 'CapEff:	0000000000000000'
has other '/dev/null 20666 1:3'
has other 'mount /given ro,nosuid,nodev,relatime '"$(awk '$5 == "/" {for (i = 7; i <= NF; i++) if ($i == "-") {print $(i + 1); exit}}' /proc/self/mountinfo)"

# Read as runc reads it: a member that is null is not there, one given twice is the second, a kind of hook with none
# in it and no resources asked for are nothing; where it runs is made when nothing is there (in a root that is then
# read-only); a mount whose destination is a link lands on what the link leads to, in the box's root.
mkdir -p "$t/read/rootfs/etc" "$t/read/rootfs/target"
ln -s /target/real "$t/read/rootfs/etc/link" && echo "the root's" > "$t/read/rootfs/target/real"
# (and a link that climbs out of the root, as far as the host's own paths: in the box it leads nowhere but the box,
# to the place of that name the root itself has)
ln -s "../../../../../../../../../../../..$t/outside" "$t/read/rootfs/climbs" && mkdir -p "$t/read/rootfs$t/outside"
bundle read <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe", "first"], "args": ["/probe", "see:/etc/link", "see:/target/real", "see:/climbs/file", "see:/up/file"], "cwd": "/made/for/it", "env": null,
  "capabilities": {}, "noNewPrivileges": true, "rlimits": null, "user": {"uid": 7, "gid": 7, "additionalGids": null}},
 "root": {"path": "rootfs", "readonly": true}, "hostname": null, "hooks": {"prestart": [], "poststop": null},
 "mounts": [$dev, {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/etc/link", "type": "bind", "source": "$t/given/file", "options": ["bind", "ro"]},
  {"destination": "/climbs/file", "type": "bind", "source": "$t/given/file", "options": ["bind", "ro"]},
  {"destination": "/../../../up/file", "type": "bind", "source": "$t/given/file", "options": ["bind", "ro"]}],
 "linux": {"resources": {}, "seccomp": null, "cgroupsPath": null, $hidden,
  "namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}]}}
JSON
both read 0
has read 'fds 0 1 2'
has read 'uid 7 gid 7 groups 0 pid 1'
has read 'cwd /made/for/it'
has read 'arg see:/etc/link'
has read 'see /etc/link 120777 -> /target/real = given'
has read 'see /target/real 100644 = given'
has read 'see /climbs/file 100644 = given'
has read 'see /up/file 100644 = given'
n=$((n + 1)); ! grep -qx 'arg first' "$t/read.muk" || no "read: args given twice were both read"
n=$((n + 1)); [ ! -e "$t/outside" ] && [ ! -e "$t/up" ] && [ ! -e "$t/read/up" ] || no "read: a mount's destination was made outside the box's root"

# HOME, given none, is the home the box's /etc/passwd has for the one it runs as: its first entry for that one, a
# line that is no entry, or whose user is no number, being no one's.
mkdir -p "$t/homed/rootfs/etc"
printf '%s\n' 'not an entry' 'short:x' 'root:x:0:0:root:/root:/bin/sh' 'nouid:x:abc:5:x:/wrong:/bin/sh' 'me:x:1001:1001:Me:/home/me:/bin/sh' \
  'later:x:1001:1001:Me:/home/later:/bin/sh' > "$t/homed/rootfs/etc/passwd"
bundle homed <<JSON
{"ociVersion": "1.0.2",
 "process": {"user": {"uid": 1001, "gid": 1001}, "args": ["/probe"], "cwd": "/", "capabilities": {}, "noNewPrivileges": true},
 "root": {"path": "rootfs"}, "mounts": [$dev, {"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}], $hidden}}
JSON
both homed 0
has homed 'uid 1001 gid 1001 groups 0 pid 1'
has homed 'env HOME=/home/me'

# Namespaces that are there already are joined, not made: the box is in the network and UTS namespaces of a process
# that has its own, and its devices are made as any box's are.
unshare --net --uts sleep 300 &
holder=$!
i=0
until [ "$(readlink "/proc/$holder/ns/net" 2> /dev/null)" != "$(readlink /proc/self/ns/net)" ] && [ "$(readlink "/proc/$holder/ns/uts" 2> /dev/null)" != "$(readlink /proc/self/ns/uts)" ]; do
  i=$((i + 1)); [ "$i" -lt 500 ] || no "joined: no process with namespaces of its own"
  sleep 0.01
done
bundle joined <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe", "see:/proc/self/ns/net", "see:/proc/self/ns/uts"], "cwd": "/", "capabilities": {}, "noNewPrivileges": true},
 "root": {"path": "rootfs"}, "hostname": "joined",
 "mounts": [$dev, {"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "ipc"}, {"type": "mount"}, {"type": "network", "path": "/proc/$holder/ns/net"}, {"type": "uts", "path": "/proc/$holder/ns/uts"}],
  $hidden}}
JSON
# (each is lent by its own path, as the kernel names a process's namespaces: one that is not lent is no box's to
# join, which hostile.sh checks)
lent=$lends; lends="$lends --lend /proc/$holder/ns/net --lend /proc/$holder/ns/uts"
both joined 0
lends=$lent
kill "$holder" 2> /dev/null || :
has joined "see /proc/self/ns/net 120777 -> $(readlink /proc/self/ns/net | sed 's/[0-9]*]$//')$(sed -n 's|^see /proc/self/ns/net .*\[\([0-9]*\)]$|\1|p' "$t/joined.muk")]"
n=$((n + 1)); ! grep -qx "see /proc/self/ns/net 120777 -> $(readlink /proc/self/ns/net)" "$t/joined.muk" || no "joined: the box is in the host's network namespace"
has joined 'host joined domain (none)'
# (a network lent is as its lender left it: this one's loopback was never brought up)
has joined 'lo down'
has joined '/dev/null 20666 1:3'

# The floor, where config.json asks for less: it gains no privilege, has no capability it does not name, has a /dev
# of its own with nothing made in the root, opens no device the root holds, and has /proc's ways to the host hidden
# or read-only.
mkdir -p "$t/floor/rootfs" && mknod "$t/floor/rootfs/disk" c 1 3 && chmod 666 "$t/floor/rootfs/disk"
bundle floor <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe", "see:/disk", "see:/dev/null"], "cwd": "/", "noNewPrivileges": false},
 "root": {"path": "rootfs"}, "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}]}}
JSON
n=$((n + 1))
st=0; (cd "$t/floor" && "$muk" run $lends -b . x) > "$t/floor.muk" 2> "$t/floor.err" || st=$?
[ "$st" = 0 ] || no "floor: muk ended $st: $(cat "$t/floor.err")"
has floor 'NoNewPrivs:	1'
has floor 'CapEff:	0000000000000000'
has floor 'CapBnd:	0000000000000000'
begins floor 'mount /dev rw,nosuid'
has floor 'see /disk 20666 !13'
has floor 'see /dev/null 20666'
begins floor 'mount / rw,nodev'
# (each of them this kernel has: covered, or read-only)
for path in /proc/acpi /proc/asound /proc/kcore /proc/keys /proc/latency_stats /proc/timer_list /proc/timer_stats /proc/sched_debug /proc/scsi; do
  [ ! -e "$path" ] || begins floor "mount $path "
done
for path in /proc/bus /proc/fs /proc/irq /proc/sys /proc/sysrq-trigger; do
  [ ! -e "$path" ] || begins floor "mount $path ro"
done
n=$((n + 1)); [ ! -e "$t/floor/rootfs/dev/null" ] || no "floor: a device was made in the root itself"

# A box is not run in the host's UTS namespace, so no name it is given is the host's.
bundle named <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "hostname": "not-the-hosts", "linux": {"namespaces": [{"type": "mount"}, {"type": "pid"}, {"type": "ipc"}]}}
JSON
before=$(cat /proc/sys/kernel/hostname)
refuses named 'pid, ipc and uts namespaces of its own'
n=$((n + 1)); [ "$(cat /proc/sys/kernel/hostname)" = "$before" ] || no "named: the host's name was changed"
else
  echo "# not root: the bundles that want root are left out"
fi

# A user namespace, the one who runs this root in it: the devices are the host's, bound. (Run by root, its root is the
# host's root, mapped: the floor's paths are hidden from it as from a box in no user namespace, so runc is told them.)
bundle user <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe"], "cwd": "/", "env": ["HOME=/home"], "noNewPrivileges": true, "capabilities": {}},
 "root": {"path": "$t/user/rootfs", "readonly": true}, "hostname": "mine",
 "mounts": [
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}], $hidden}}
JSON
both user 0
has user 'uid 0 gid 0 groups 0 pid 1'
has user 'host mine domain (none)'
has user 'env HOME=/home'
has user '/dev/null 20666 1:3'
begins user 'mount /dev/null '
has user 'write in / 30'

# OCI ignores consoleSize without a terminal, including sizes outside Linux's winsize range.
# Place it before terminal, and exercise both an explicit false and the omitted default.
for mode in false unset; do
  value=; [ "$mode" != false ] || value='"terminal": false, '
  sed -e 's@"path": "[^"]*/user/rootfs"@"path": "rootfs"@' \
      -e 's@"process": {@"process": {"consoleSize": {"height": 65536, "width": 70000}, '"$value"'@' \
      "$t/user/config.json" | bundle "console-off-$mode"
  both "console-off-$mode" 0 < /dev/null
  n=$((n + 1))
  ! grep -q '^size ' "$t/console-off-$mode.muk" || no "console-off-$mode: a terminal was made"
done

# Unknown properties have no effect even inside named objects. Compare each runtime with itself: Muk imposes its
# floor on both bundles, independently of which protections runc adds by default. Compare guest output unfiltered.
for variant in extensions-base extensions; do
  metadata=; [ "$variant" != extensions ] || metadata='"x-metadata": {"nested": [1, 2e2, null]}, '
  bundle "$variant" <<JSON
{${metadata}"ociVersion": "1.2.1",
 "process": {${metadata}"args": ["/probe", "seven"], "cwd": "/",
  "user": {${metadata}"uid": 0, "gid": 0}, "capabilities": {${metadata}"bounding": []}},
 "root": {${metadata}"path": "rootfs", "readonly": true},
 "mounts": [{${metadata}"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {${metadata}"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"},
   {${metadata}"type": "mount"}, {"type": "user"}],
  "uidMappings": [{${metadata}"containerID": 0, "hostID": $(id -u), "size": 1}],
  "gidMappings": [{${metadata}"containerID": 0, "hostID": $(id -g), "size": 1}]},
 "hooks": {${metadata}"prestart": []}}
JSON
done
same_output extensions-base extensions 7 < /dev/null
has extensions 'arg seven'

# The network muk itself is in, lent to a box in a user namespace of its own: the box is in it as it is. Nothing is
# joined: one who is not root may join no namespace, the one it is in neither, so a box of such a one has the
# host's network only this way. (Run by muk alone: runc joins by the path, which only root may.)
bundle own-net <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe", "see:/proc/self/ns/net"], "cwd": "/", "noNewPrivileges": true, "capabilities": {}},
 "root": {"path": "$t/own-net/rootfs", "readonly": true}, "hostname": "mine",
 "mounts": [
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}, {"type": "network", "path": "/proc/self/ns/net"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
n=$((n + 1))
st=0; (cd "$t/own-net" && "$muk" run $lends --lend /proc/self/ns/net -b . "muk$n") > "$t/own-net.muk" 2> "$t/own-net.muk.err" || st=$?
[ "$st" = 0 ] || no "own-net: muk ended $st, not 0: $(cat "$t/own-net.muk.err")"
has own-net "see /proc/self/ns/net 120777 -> $(readlink /proc/self/ns/net)"
has own-net 'uid 0 gid 0 groups 0 pid 1'
# (and a network that is not the one muk is in is still joined, or refused to one who may not: the box above, `joined`)

# Every name config.h's tables have is known by it: every capability is given, and every
# option of a mount that is a flag is taken as one (the file system is given none of them, and would refuse it).
names() { sed -n "/^static const struct {.*} $1\[\]/,/}};/p" "$here/../../src/bundle/config.h" | grep -o '"[A-Za-z_]*"' | tr -d '"'; }
caps=$(names CAPS | sed 's/.*/"CAP_&"/' | paste -sd, -)
flags=$(names OPTIONS | grep -vx 'bind\|rbind' | sed 's/.*/"&"/' | paste -sd, -)
n=$((n + 1)); [ "$(names CAPS | wc -l)" = 41 ] && [ "$(names OPTIONS | wc -l)" = 34 ] || no "config.h's tables are not read: $(names CAPS | wc -l) capabilities, $(names OPTIONS | wc -l) options"
bundle every <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/", "capabilities": {"bounding": [$caps], "effective": [$caps], "permitted": [$caps]}},
 "root": {"path": "$t/every/rootfs"},
 "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"}, {"destination": "/every", "type": "tmpfs", "source": "tmpfs", "options": [$flags]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
n=$((n + 1))
st=0; (cd "$t/every" && "$muk" run $lends -b . x) > "$t/every.muk" 2> "$t/every.err" || st=$?
[ "$st" = 0 ] || no "every: muk ended $st: $(cat "$t/every.err")"
has every "CapBnd:	$(printf '%016x' $(( (1 << $(($(cat /proc/sys/kernel/cap_last_cap) + 1))) - 1 )))"
has every "CapEff:	$(printf '%016x' $(( (1 << $(($(cat /proc/sys/kernel/cap_last_cap) + 1))) - 1 )))"
begins every 'mount /every '

# What no box asks the kernel: each call the filter names is answered as it says (EPERM, or ENOSYS as a kernel
# without it would), the two that are refused by what they are asked are refused for that and not otherwise,
# another ABI's calls are not there, and what is not named is the box's to ask.
named=$(sed -n '/^static const struct { u16 nr; u8 answer; } FILTER/,/^};/p' "$here/../../src/box/filter.h" | grep -o '{[0-9]*, [AD][A-Z]*}' | tr -d '{},' | sed 's/DENIED/1/; s/ABSENT/38/')
n=$((n + 1)); [ "$(echo "$named" | wc -l)" -ge 50 ] || no "the filter is not read"
bundle asked <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe", $(echo "$named" | sed 's/^\([0-9]*\) .*/"asks:\1",/' | tr '\n' ' ')
   "asks:16:0:21522", "asks:16:0:21532", "asks:16:0:21505", "asks:56:268435456", "asks:1073741863", "asks:39"], "cwd": "/"},
 "root": {"path": "$t/asked/rootfs"}, "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
n=$((n + 1))
st=0; (cd "$t/asked" && "$muk" run $lends -b . x < /dev/null) > "$t/asked.muk" 2> "$t/asked.err" || st=$?
[ "$st" = 0 ] || no "asked: muk ended $st: $(cat "$t/asked.err")"
has asked 'Seccomp:	2'
echo "$named" | while read -r nr answer; do
  grep -qx "asks $nr $answer" "$t/asked.muk" || { echo "not ok: asked: call $nr was answered $(sed -n "s/^asks $nr //p" "$t/asked.muk"), not $answer" >&2; exit 1; }
done || exit 1
has asked 'asks 16:0:21522 1'
has asked 'asks 16:0:21532 1'
n=$((n + 1)); ! grep -qx 'asks 16:0:21505 1' "$t/asked.muk" || no "asked: an ioctl that types nothing was refused"
has asked 'asks 56:268435456 1'
has asked 'asks 1073741863 38'
has asked 'asks 39 0'

# A terminal, and where muk ends: made in the box and the box's own (it is its three descriptors, it opens by its
# names, it has the size asked for); its other end is sent to the one who listens at the socket, which here writes
# down what the terminal shows. muk keeps nothing of it: with no one to take it there is no terminal.
shown() { # shown NAME OUT COMMAND...: COMMAND run in NAME's bundle, a taker listening at $t/console.sock; what the box's terminal showed is in OUT
  name=$1 out=$2; shift 2
  rm -f "$t/console.sock"
  "$t/taker" "$t/console.sock" > "$out.raw" 2> "$out.err" &
  taker=$!
  i=0
  until [ -S "$t/console.sock" ]; do
    i=$((i + 1)); [ "$i" -lt 500 ] || no "$name: no one listens for its terminal: $(cat "$out.err")"
    sleep 0.01
  done
  st=0; (cd "$t/$name" && "$@") > /dev/null 2> "$out.said" < /dev/null || st=$?
  [ "$st" = 0 ] || { kill "$taker" 2> /dev/null; no "$name: $1 ended $st: $(cat "$out.said")"; }
  wait "$taker" || no "$name: its terminal's other end was not taken: $(cat "$out.err")"
  tr -d '\r' < "$out.raw" > "$out"
}
bundle console <<JSON
{"ociVersion": "1.0.2",
 "process": {"consoleSize": {"height": 31, "width": 97}, "terminal": true, "args": ["/probe", "see:/dev/tty", "see:/dev/console", "see:/proc/self/fd/0"],
  "cwd": "/", "capabilities": {}, "noNewPrivileges": true},
 "root": {"path": "rootfs"},
 "mounts": [$dev, {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}], $hidden}}
JSON
n=$((n + 1))
shown console "$t/console.muk" "$muk" run $lends -b . --console-socket "$t/console.sock" c
has console 'fds 0 1 2'
has console 'size 31 97'
has console 'see /dev/tty 20666'
has console 'see /dev/console 20620'
has console 'see /proc/self/fd/0 120700 -> /dev/pts/0'
if [ "$(id -u)" = 0 ] && command -v runc > /dev/null; then
  n=$((n + 1))
  # (runc gives a terminal's other end away only where it does not stay itself: started and left, -d)
  shown console.for-runc "$t/console.runc" runc --root "$t/state" run -d -b . --console-socket "$t/console.sock" "runc$n"
  runc --root "$t/state" delete -f "runc$n" 2> /dev/null || :
  sed '/^mount /s/nodev,//; /^Seccomp:/d' "$t/console.muk" | sort > "$t/console.a"; sed '/^mount /s/nodev,//; /^Seccomp:/d' "$t/console.runc" | sort > "$t/console.b"
  cmp -s "$t/console.a" "$t/console.b" || { diff "$t/console.a" "$t/console.b" | head -20 >&2; no "console: muk (<) and runc (>) differ"; }
fi
n=$((n + 1))
st=0; (cd "$t/console" && "$muk" run $lends -b . --console-socket "$t/no-one-there" c) > "$t/console.out" 2> "$t/console.err" || st=$?
[ "$st" = 1 ] && [ ! -s "$t/console.out" ] && grep -q 'no one is listening' "$t/console.err" || no "console: no one listening: muk ended $st: $(cat "$t/console.err")"
n=$((n + 1))
st=0; (cd "$t/user" && "$muk" run $lends -b . --console-socket "$t/console.sock" c) > "$t/console.out" 2> "$t/console.err" || st=$?
[ "$st" = 1 ] && [ ! -s "$t/console.out" ] && grep -q 'asks for no terminal' "$t/console.err" || no "console: a socket and no terminal asked for: muk ended $st: $(cat "$t/console.err")"

# What it does not run: a filter it cannot make yet is not left out; a terminal; hooks; no program; what is not JSON.
bundle filter <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"]}, "linux": {"namespaces": [{"type": "mount"}], "seccomp": {"defaultAction": "SCMP_ACT_ALLOW"}}}
JSON
refuses filter 'linux.seccomp'
bundle terminal <<'JSON'
{"ociVersion":"1.2.0","process": {"terminal": true, "args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}]}}
JSON
refuses terminal 'process.terminal: its other end goes to the one who asks for it'
bundle hooks <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"]}, "hooks": {"prestart": [{"path": "/bin/true"}]}, "linux": {"namespaces": [{"type": "mount"}]}}
JSON
refuses hooks 'hooks'
bundle nothing <<'JSON'
{"ociVersion":"1.2.0","process": {"args": [], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}]}}
JSON
refuses nothing 'process.args'
bundle nowhere <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "here"}, "linux": {"namespaces": [{"type": "mount"}]}}
JSON
refuses nowhere 'process.cwd'
bundle shared <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "pid"}]}}
JSON
refuses shared 'a mount namespace'
bundle hosts <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}, {"type": "ipc"}, {"type": "uts"}]}}
JSON
refuses hosts 'pid, ipc and uts namespaces of its own'
bundle name <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "capabilities": {"bounding": ["CAP_NO_SUCH"]}}, "linux": {"namespaces": [{"type": "mount"}]}}
JSON
refuses name 'no such name: CAP_NO_SUCH'
bundle torn <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"
JSON
refuses torn 'config.json'
bundle missing <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/no-such-program"], "cwd": "/"}, "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
refuses missing 'exec /no-such-program (errno 2)'
mkdir "$t/empty"
refuses empty 'open config.json (errno 2)'

# A number is what it says or it is refused: none is cut to fit (4294967296 would be 0, root), none below zero, none
# with a fraction; a limit says which it is; what confines a box and is not done here is not passed over.
refused() { # refused NAME WORDS MEMBERS: a box with MEMBERS (of the whole, after its process) is not run, and muk says WORDS
  bundle "$1" <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, $3, "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}]}}
JSON
  refuses "$1" "$2"
}
in_process() { # in_process NAME WORDS MEMBERS: the same, MEMBERS being its process's
  bundle "$1" <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/", $3}, "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}]}}
JSON
  refuses "$1" "$2"
}
in_linux() { # in_linux NAME WORDS MEMBERS: the same, MEMBERS being linux's
  bundle "$1" <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}], $3}}
JSON
  refuses "$1" "$2"
}
in_process wraps 'a number is greater than what it sets can be' '"user": {"uid": 4294967296}'
in_process nobody 'a number is greater than what it sets can be' '"user": {"gid": 4294967295}'
in_process huge 'a number is greater than what it sets can be' '"user": {"uid": 18446744073709551617}'
in_process below 'a whole number, zero or more, is wanted' '"user": {"uid": -1}'
in_process part 'a whole number, zero or more, is wanted' '"user": {"uid": 1.5}'
in_process power 'a whole number, zero or more, is wanted' '"user": {"uid": 1e3}'
in_process mask 'a number is greater than what it sets can be' '"user": {"umask": 512}'
in_process untyped 'process.rlimits' '"rlimits": [{"soft": 0, "hard": 0}]'
in_process repeated-limit 'process.rlimits: one kind is there twice' '"rlimits": [{"type": "RLIMIT_NOFILE", "soft": 1024, "hard": 1024}, {"type": "RLIMIT_NOFILE", "soft": 1024, "hard": 1024}]'
in_process changed-limit 'process.rlimits: one kind is there twice' '"rlimits": [{"type": "RLIMIT_NOFILE", "soft": 1024, "hard": 1024}, {"type": "RLIMIT_NOFILE", "soft": 1024, "hard": 2048}]'
in_process over 'a number is greater than what it sets can be' '"rlimits": [{"type": "RLIMIT_NOFILE", "soft": 18446744073709551616, "hard": 1}]'
in_process armor 'process.apparmorProfile' '"apparmorProfile": "box"'
in_process label 'process.selinuxLabel' '"selinuxLabel": "box"'
in_process score 'process.oomScoreAdj' '"oomScoreAdj": 100'
in_linux limits 'linux.resources.memory' '"resources": {"memory": {"limit": 1048576}}'
in_linux allowed 'linux.resources.devices' '"resources": {"devices": [{"allow": false, "access": "rwm"}, {"allow": true, "type": "c", "major": 1, "minor": 3, "access": "rwm"}]}'
in_process makes 'CAP_MKNOD' '"capabilities": {"bounding": ["CAP_MKNOD"], "effective": ["CAP_MKNOD"]}'
in_linux group 'linux.cgroupsPath' '"cgroupsPath": "/box"'
in_linux tuned 'linux.sysctl' '"sysctl": {"net.ipv4.ip_forward": "1"}'
in_linux spread 'linux.rootfsPropagation' '"rootfsPropagation": "shared"'
refused owners 'mounts.uidMappings' '"mounts": [{"destination": "/x", "type": "bind", "source": "/", "uidMappings": []}]'
refused nowhere-to 'a mount' '"mounts": [{"destination": "x", "type": "tmpfs"}]'
bundle twice <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}, {"type": "ipc"}, {"type": "ipc"}]}}
JSON
refuses twice 'twice'
bundle later <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}, {"type": "time"}]}}
JSON
refuses later 'no such namespace is made here: time'
# What follows the text is not passed over, a NUL before it or not.
bundle follows <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}]}} {}
JSON
refuses follows 'something follows it'
bundle hidden <<'JSON'
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "linux": {"namespaces": [{"type": "mount"}]}}
JSON
printf '\0{"ociVersion":"1.2.0","process": {"args": ["/other"]}}' >> "$t/hidden/config.json"
refuses hidden 'something follows it'
# Nesting as deep as the text is long, in a member muk does not read: refused in words at the depth it reads to
# (128), never followed down its stack.
bundle deep <<JSON
{"extension": $(awk 'BEGIN {for (i = 0; i < 100000; i++) printf "["; for (i = 0; i < 100000; i++) printf "]"}'), "process": {"args": []}}
JSON
refuses deep 'a value is nested too deeply'
# More than is read is said to be, not read in part.
bundle long <<JSON
{"annotations": {"a": "$(awk 'BEGIN {for (i = 0; i < 1100000; i++) printf "x"}')"}, "process": {"args": ["/probe"], "cwd": "/"}}
JSON
refuses long 'it is longer than is read'
# What it is told to do is all read: no option it does not know, no word after the box's name.
usage() { # usage WORDS...: muk does not run with them, and says how it is used
  n=$((n + 1))
  st=0; (cd "$t/user" && "$muk" "$@") > "$t/usage.out" 2> "$t/usage.err" || st=$?
  [ "$st" = 1 ] && [ ! -s "$t/usage.out" ] && grep -q 'usage: muk run' "$t/usage.err" || no "muk $*: ended $st: $(cat "$t/usage.out" "$t/usage.err")"
}
usage
usage start
usage run --bundle
usage run --detach -b . x
usage run -b . x y
usage run -b . -x

# Text of every kind that is not a config.json: muk says so and ends, 1; it is never ended by a signal and never
# waits. Each is the user bundle's, cut short at every length or with one byte of it changed.
n=$((n + 1))
mkdir "$t/torn-at" && cp -R "$t/user/rootfs" "$t/torn-at/rootfs"
size=$(wc -c < "$t/user/config.json")
i=0
while [ "$i" -lt "$((size - 1))" ]; do # (all of it but the line feed at its end is all of it)
  head -c "$i" "$t/user/config.json" > "$t/torn-at/config.json"
  st=0; (cd "$t/torn-at" && timeout 20 "$muk" run $lends -b . x) > /dev/null 2>&1 || st=$?
  [ "$st" = 1 ] || no "config.json cut at $i bytes: muk ended $st"
  i=$((i + 1))
done
n=$((n + 1))
for with in '"' '\\' '{' '}' '[' ']' ',' ':' 'x' '9' '-' ' '; do
  i=0
  while [ "$i" -lt "$size" ]; do
    { head -c "$i" "$t/user/config.json"; printf '%s' "$with"; tail -c +"$((i + 2))" "$t/user/config.json"; } > "$t/torn-at/config.json"
    st=0; (cd "$t/torn-at" && timeout 20 "$muk" run $lends -b . x) > /dev/null 2>&1 || st=$?
    [ "$st" = 0 ] || [ "$st" = 1 ] || no "config.json with $with at $i: muk ended $st"
    i=$((i + 7))
  done
done

# A member given twice is the second, however short: of the first's arguments and environment nothing is left after
# it (each is handed to the program as a list that ends where it ends; before, the first's came after the second's,
# from where the second ended).
bundle short <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe", "unwanted", "more"], "args": ["/probe"], "cwd": "/",
  "env": ["KEEP=one", "REMOVE=two", "STALE=three"], "env": ["HOME=/chosen"], "noNewPrivileges": true, "capabilities": {}},
 "root": {"path": "$t/short/rootfs", "readonly": true},
 "mounts": [
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}], $hidden}}
JSON
both short 0
has short 'env HOME=/chosen'
n=$((n + 1)); [ "$(grep '^arg ' "$t/short.muk" | tr '\n' ' ')" = 'arg /probe ' ] || no "short: arguments of the list given first were handed on: $(grep '^arg ' "$t/short.muk" | tr '\n' ' ')"
n=$((n + 1)); [ "$(grep -c '^env ' "$t/short.muk")" = 1 ] || no "short: the environment is not the list given second alone: $(grep '^env ' "$t/short.muk" | tr '\n' ' ')"

# HOME, given none, where the box's /etc/passwd has no entry for the one it runs as: / (before: all the file said,
# from its first byte). The environment given twice, the second time empty, is empty but for it. And the same of a
# file with nothing in it.
mkdir -p "$t/nohome/rootfs/etc" && printf 'someone:x:1001:1001:Test User:/home/someone:/bin/sh\n' > "$t/nohome/rootfs/etc/passwd"
bundle nohome <<JSON
{"ociVersion": "1.0.2",
 "process": {"args": ["/probe"], "cwd": "/", "env": ["A=1", "B=2"], "env": [], "noNewPrivileges": true, "capabilities": {}},
 "root": {"path": "$t/nohome/rootfs", "readonly": true},
 "mounts": [
  {"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}], $hidden}}
JSON
both nohome 0
has nohome 'env HOME=/'
n=$((n + 1)); [ "$(grep -c '^env ' "$t/nohome.muk")" = 1 ] || no "nohome: the environment is not HOME alone: $(grep '^env ' "$t/nohome.muk" | tr '\n' ' ')"
: > "$t/nohome/rootfs/etc/passwd"
n=$((n + 1))
st=0; (cd "$t/nohome" && timeout 20 "$muk" run $lends -b . x) > "$t/empty.muk" 2> "$t/empty.err" || st=$?
[ "$st" = 0 ] || no "an empty /etc/passwd: muk ended $st: $(cat "$t/empty.err")"
grep -qxF 'env HOME=/' "$t/empty.muk" || no "an empty /etc/passwd: the box did not say: env HOME=/"

# The box's own files are anything: an /etc/passwd that is a pipe no one writes to is not waited on.
mkdir -p "$t/pipe/rootfs/etc" && mkfifo "$t/pipe/rootfs/etc/passwd"
bundle pipe <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/"}, "root": {"path": "$t/pipe/rootfs"},
 "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
n=$((n + 1))
st=0; (cd "$t/pipe" && timeout 20 "$muk" run $lends -b . x) > "$t/pipe.muk" 2> "$t/pipe.err" || st=$?
[ "$st" = 0 ] || no "pipe: muk ended $st: $(cat "$t/pipe.err")"
has pipe 'env HOME=/'

# Started with its three closed, it does not put what it opens in their places: the box has three, and they are
# the place nothing is read from.
n=$((n + 1))
st=0; (cd "$t/user" && "$muk" run $lends -b . x 0<&- 1>&- 2>&-) || st=$?
[ "$st" = 0 ] || no "closed: muk ended $st"
n=$((n + 1))
st=0; (cd "$t/user" && "$muk" run $lends -b . x 0<&- 2>&-) > "$t/closed.muk" || st=$?
[ "$st" = 0 ] && grep -qx 'fds 0 1 2' "$t/closed.muk" || no "closed: muk ended $st, the box said: $(head -1 "$t/closed.muk")"

# Many at once on one root that has none of the places its mounts go: each makes what is missing, and what another
# made meanwhile is not in its way.
bundle crowd <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe"], "cwd": "/a/place/of/its/own"}, "root": {"path": "$t/crowd/rootfs"},
 "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/a/b/c/file", "type": "bind", "source": "$t/crowd/config.json", "options": ["bind", "ro"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
n=$((n + 1))
for round in 1 2 3 4; do
  rm -rf "$t/crowd/rootfs/a" "$t/crowd/rootfs/proc" "$t/crowd/rootfs/dev"
  for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24; do
    (cd "$t/crowd" && "$muk" run $lends -b . x > /dev/null 2> "$t/crowd.err.$i" || echo "$i" >> "$t/crowd.failed") &
  done
  wait
  [ ! -e "$t/crowd.failed" ] || no "crowd: round $round: $(for i in $(cat "$t/crowd.failed"); do cat "$t/crowd.err.$i"; done | sort | uniq -c | head -3)"
done

# The box ends when muk does, however muk is ended; a signal sent to muk is the box's.
bundle waits <<JSON
{"ociVersion":"1.2.0","process": {"args": ["/probe", "wait"], "cwd": "/"}, "root": {"path": "$t/waits/rootfs"},
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
  "uidMappings": [{"containerID": 0, "hostID": $(id -u), "size": 1}], "gidMappings": [{"containerID": 0, "hostID": $(id -g), "size": 1}]}}
JSON
started() { # started: muk is running the waits bundle; its pid is $m, its box's $kid (the probe, which has said all it says)
  : > "$t/waits.muk" # what the box before it said is not taken for this one's
  (cd "$t/waits" && exec "$muk" run $lends -b . w) > "$t/waits.muk" 2> "$t/waits.err" &
  m=$!
  i=0
  until grep -q '^write in' "$t/waits.muk" 2> /dev/null; do
    i=$((i + 1)); [ "$i" -lt 500 ] || no "waits: the box did not start: $(cat "$t/waits.err")"
    sleep 0.01
  done
  kid=$(cat "/proc/$m/task/$m/children"); kid=${kid% }
  [ -n "$kid" ] && [ -e "/proc/$kid" ] || no "waits: muk has no box"
}
n=$((n + 1))
started
kill -9 "$m"; wait "$m" 2> /dev/null || :
i=0
while [ -e "/proc/$kid" ] && ! grep -q '^State:.Z' "/proc/$kid/status" 2> /dev/null; do
  i=$((i + 1)); [ "$i" -lt 500 ] || { kill -9 "$kid"; no "waits: muk was killed and its box went on"; }
  sleep 0.01
done
n=$((n + 1))
started
kill -TERM "$m"; st=0; wait "$m" || st=$?
[ "$st" = 143 ] || no "waits: SIGTERM to muk: it ended $st, not 143 as its box did when the signal was passed on to it"
echo "ok $n"
