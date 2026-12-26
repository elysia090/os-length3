/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef SODS_VMIO_H
#define SODS_VMIO_H
#include <linux/types.h>

/* Fixed geometry, little endian, no guest pointers in the protocol. */
#define VM_ROOT 0x40000000ULL
#define VM_IO_GPA   0x80000000ULL
#define VM_MAGIC 0x53444f53U
#define VM_VERSION 1U
#define VM_PAGE 4096U
#define VM_END  0x501
#define VM_READY_PORT 0x502
enum vm_state { VM_READY, VM_DONE, VM_PANIC };
#define VM_BATCH 0

struct vm_ring {
	__u32 head, tail; /* monotonically increasing modulo 2^32 */
	__u32 deferred; /* stdin: the host has yet to supply it */
	__u32 eof;
};

struct vm_control {
	__u32 magic, version, mode, image_size;
	__u32 state, wait_status, reserved, overflow;
	struct vm_ring ring[3];
	__u64 faults, reads, populated, reserved64;
	__u32 args_size;
	__u8 args[3840]; /* NUL-terminated argv, no shell expansion */
	__u8 seed[32];
};

struct vm_io {
	union {
		struct vm_control ctl;
		__u8 page[VM_PAGE];
	};
	__u8 data[3][VM_PAGE];
};
#endif
