#!/bin/sh
# Apply once to a clean, disposable tree. Rebuilds only refresh our own sources.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
: "${KBUILD_OUTPUT:?set an absolute out-of-tree build path}"
export ARCH=x86_64 LOCALVERSION= KBUILD_BUILD_VERSION=1
export KBUILD_BUILD_TIMESTAMP='2026-01-01 00:00:00 UTC' KBUILD_BUILD_USER=sods KBUILD_BUILD_HOST=build
test "$(make -s kernelversion)" = 6.12.117
if ! grep -q '^config EROFS_FS_RAM$' fs/Kconfig; then
    patch -p1 --batch < "$src/hooks.patch"
fi
if ! grep -q '^void sods_prefill(' mm/memory.c; then
    patch -p1 --batch < "$src/placement.patch"
fi
for f in ramfs.c vmio.c vmio.h; do
    cmp -s "$src/$f" "fs/sods_$f" || cp "$src/$f" "fs/sods_$f"
done
cfg=$KBUILD_OUTPUT/.config
make -s tinyconfig
# TCP/IP has only the loopback device: programs of one request reach each other.
# Folios of 16 to 64 KiB: one fault, one count and one unmap serve up to 16
# pages. Whole 2 MiB pages stay off, and with them their daemon.
scripts/config --file "$cfg" \
    -e TRANSPARENT_HUGEPAGE -d TRANSPARENT_HUGEPAGE_ALWAYS -e TRANSPARENT_HUGEPAGE_NEVER \
    -e CMDLINE_BOOL --set-str CMDLINE "thp_anon=16K-64K:always" \
    -d PCI -d ACPI -d SMP -d MODULES -d BLK_DEV_INITRD -d RELOCATABLE -d RANDOMIZE_BASE \
    --set-val PHYSICAL_START 0x200000 -d CC_OPTIMIZE_FOR_SIZE -e CC_OPTIMIZE_FOR_PERFORMANCE -e SLUB_TINY -d X86_5LEVEL \
    -d HYPERVISOR_GUEST -d PARAVIRT -d KVM_GUEST -e HZ_100 -d HZ_250 \
    -e HIGH_RES_TIMERS -d HZ_PERIODIC -e NO_HZ_IDLE -e PREEMPT_NONE \
    -d KALLSYMS -d X86_MCE -d MTRR -e PRINTK -e BUG -e MULTIUSER -e POSIX_TIMERS \
    -e BINFMT_ELF -e BINFMT_SCRIPT -e SYSVIPC -e POSIX_MQUEUE -e FUTEX -e FILE_LOCKING -e SHMEM -e TMPFS -e PROC_FS -e EPOLL \
    -e SIGNALFD -e EVENTFD -e TIMERFD -e SYSFS -e DEVTMPFS -d INPUT -d TTY -e NET -e UNIX -e INET -d IPV6 -d NETWORK_FILESYSTEMS -d BLOCK \
    -d NETDEVICES -d WIRELESS -d INET_DIAG -d TCP_CONG_ADVANCED -d IP_MULTICAST -d IP_PNP \
    -d SUSPEND -d HIBERNATION -d KEXEC -d SWAP -d INOTIFY_USER -e EROFS_FS_RAM
make -s olddefconfig
for key in 64BIT NO_HZ_IDLE HZ_100 HIGH_RES_TIMERS BINFMT_ELF TMPFS EPOLL EROFS_FS_RAM UNIX INET DEVTMPFS SYSFS POSIX_MQUEUE SYSVIPC BINFMT_SCRIPT FUTEX SIGNALFD TIMERFD EVENTFD TRANSPARENT_HUGEPAGE; do
    grep -qx "CONFIG_$key=y" "$cfg" || { echo "missing CONFIG_$key" >&2; exit 1; }
done
if grep -E '^CONFIG_(ACPI|PCI|SMP|MODULES|BLK_DEV_INITRD|TTY|VT|SERIAL_8250|NETDEVICES|IPV6|BLOCK|DAX|FS_DAX|LIBNVDIMM|MEMORY_HOTPLUG|MTD|ZONE_DEVICE|RANDOMIZE_BASE|EROFS_FS)=y' "$cfg"; then
    exit 1
fi
make -s -j"${JOBS:-3}" vmlinux
