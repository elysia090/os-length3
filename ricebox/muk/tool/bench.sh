#!/bin/sh
# How long muk takes: to read config.json, and to run a box whose program does nothing, from muk's start to its end.
# Each figure is of one run. Given more than one muk, they take turns, so that a busy machine is as unkind to each.
#
#   sh ricebox/muk/tool/bench.sh [-n RUNS] [MUK]...     MUK: made here when none is given
set -eu
here=$(cd "$(dirname "$0")" && pwd)
runs=300
[ "${1:-}" != -n ] || { runs=$2; shift 2; }
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
build() { sh "$here/../../toolchain/build.sh" "$1" "$2"; }
[ "$#" -ge 1 ] || { build "$here/../src/muk.c" "$t/muk"; set -- "$t/muk"; }
mkdir -p "$t/bundle/rootfs"
build "$here/nothing.c" "$t/bundle/rootfs/nothing"
build "$here/parse.c" "$t/parse"
build "$here/turns.c" "$t/turns"
# The bundle `runc spec` writes, without its terminal.
if [ "$(id -u)" = 0 ]; then user= ids='--ids 0-4294967294'
else user=',{"type":"user"}],"uidMappings":[{"containerID":0,"hostID":'$(id -u)',"size":1}],"gidMappings":[{"containerID":0,"hostID":'$(id -g)',"size":1}' ids=; fi
cat > "$t/bundle/config.json" <<JSON
{"ociVersion": "1.2.0",
 "process": {"args": ["/nothing"], "env": ["PATH=/bin", "TERM=xterm"], "cwd": "/", "user": {"uid": 0, "gid": 0}, "noNewPrivileges": true,
  "capabilities": {"bounding": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"], "effective": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"],
   "permitted": ["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"]}, "rlimits": [{"type": "RLIMIT_NOFILE", "hard": 1024, "soft": 1024}]},
 "root": {"path": "rootfs", "readonly": true}, "hostname": "box",
 "mounts": [{"destination": "/proc", "type": "proc", "source": "proc"},
  {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
  {"destination": "/dev/pts", "type": "devpts", "source": "devpts", "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"]},
  {"destination": "/dev/shm", "type": "tmpfs", "source": "shm", "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=65536k"]},
  {"destination": "/dev/mqueue", "type": "mqueue", "source": "mqueue", "options": ["nosuid", "noexec", "nodev"]},
  {"destination": "/sys", "type": "sysfs", "source": "sysfs", "options": ["nosuid", "noexec", "nodev", "ro"]}],
 "linux": {"namespaces": [{"type": "pid"}, {"type": "network"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "cgroup"}$user],
  "maskedPaths": ["/proc/acpi", "/proc/asound", "/proc/kcore", "/proc/keys", "/proc/latency_stats", "/proc/timer_list", "/proc/timer_stats", "/proc/sched_debug", "/sys/firmware", "/proc/scsi"],
  "readonlyPaths": ["/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger"]}}
JSON
"$t/parse" "$t/bundle/config.json" 20000
for muk in "$@"; do set -- "$@" "$(cd "$(dirname "$muk")" && pwd)/$(basename "$muk")"; shift; done
cd "$t/bundle"
"$t/turns" "$runs" "$#" "$@" run $ids x
