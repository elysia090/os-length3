#ifndef VM_VIRTIO_INTERNAL_H
#define VM_VIRTIO_INTERNAL_H
#include <vm/virtio.h>

/* Private scratch, never a published chain: discard on any failure. On
 * success only metadata and buffers[0..count) are initialized. */
machine_result vm_virtqueue_stage(vm_virtio *device,pl_u32 queue,vm_memory *memory,pl_u32 port,
                                  pl_u32 writable,pl_u32 maximum_bytes,vm_virtqueue_chain *scratch);
/* Commit a successful stage into disjoint device-owned storage initially
 * zeroed by open or previously written by retain. Its inactive tail stays zero. */
void vm_virtqueue_retain(vm_virtqueue_chain *destination,const vm_virtqueue_chain *staged);
#endif
