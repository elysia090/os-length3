# Freestanding x86-64 machine core; no Linux syscalls or host probes.
WASM_CC ?= clang
CC ?= cc
WASM_OUTPUT ?= build/vm.wasm
IO_TEST ?= build/io-check
VIRTQUEUE_TEST ?= build/virtqueue-check
RESIDENT_TEST ?= $(dir $(IO_TEST))resident-check
WARN := -std=c11 -Wall -Wextra -Wpedantic -Wshadow -Wconversion
INCLUDES := -Iinclude -I../support/include -I../machine-abi/include -I../artifact/include
WASM_FLAGS = --target=wasm32-unknown-unknown -O2 -ffreestanding -nostdlib \
	-Wl,--no-entry,--strip-all -Xlinker --import-memory=machine,memory \
	-Wl,--export=vm_arena_min,--export=vm_open,--export=vm_close,--export=vm_bind_state,--export=vm_access
WASM_FLAGS += -flto
WASM_FLAGS += -Wl,--export=vm_boot_prepare,--export=vm_boot_project,--export=vm_boot_initial_state
WASM_FLAGS += -Wl,--export=vm_boot_image
WASM_FLAGS += -Wl,--export=vm_boot_entropy,--export=vm_boot_control_uart
WASM_FLAGS += -Wl,--export=vm_boot_block,--export=vm_block_grant,--export=vm_block_request,--export=vm_block_offset,--export=vm_block_extent,--export=vm_block_payload,--export=vm_block_reply
WASM_FLAGS += -Wl,--export=vm_device_profile
WASM_FLAGS += -Wl,--export=vm_network_grant_bytes,--export=vm_network_ticket_bytes,--export=vm_network_grant,--export=vm_network_revoke_grant
WASM_FLAGS += -Wl,--export=vm_network_transmit,--export=vm_network_transmit_address,--export=vm_network_transmit_commit,--export=vm_network_receive_frame
WASM_FLAGS += -Wl,--export-table,--growable-table,--export=vm_slot_min,--export=vm_bind_execution,--export=vm_run,--export=vm_completed,--export=vm_source_retired
WASM_FLAGS += -Wl,--export=vm_boot_initial_segments,--export=vm_bind_segments,--export=vm_segment
WASM_FLAGS += -Wl,--export=vm_reserve,--export=vm_commit,--export=vm_abort,--export=vm_table,--export=vm_return
WASM_FLAGS += -Wl,--export=vm_reserve_pair,--export=vm_commit_pair
WASM_FLAGS += -Wl,--export=vm_read_pair
WASM_FLAGS += -Wl,--export=vm_descriptor
WASM_FLAGS += -Wl,--export=vm_transfer
WASM_FLAGS += -Wl,--export=vm_read_extent
WASM_FLAGS += -Wl,--export=vm_write_begin,--export=vm_write_word,--export=vm_write_end
WASM_FLAGS += -Wl,--export=vm_control,--export=vm_code,--export=vm_grow,--export=vm_page_prepare,--export=vm_page_commit,--export=vm_page_count
WASM_FLAGS += -Wl,--export=vm_fault,--export=vm_iret,--export=vm_msr
WASM_FLAGS += -Wl,--export=vm_software_interrupt
WASM_FLAGS += -Wl,--export=vm_system
WASM_FLAGS += -Wl,--export=vm_debug
WASM_FLAGS += -Wl,--export=vm_flag,--export=vm_boundary
WASM_FLAGS += -Wl,--export=vm_halted
WASM_FLAGS += -Wl,--export=vm_io,--export=vm_time,--export=vm_clock_commit,--export=vm_rtc_start,--export=vm_console_commit
WASM_FLAGS += -Wl,--export=vm_post_read
WASM_FLAGS += -Wl,--export=vm_clock_poll
WASM_FLAGS += -Wl,--export=vm_console_receive
WASM_FLAGS += -Wl,--export=vm_idle_clock
WASM_FLAGS += -Wl,--export=vm_source_query,--export=vm_source_extend,--export=vm_source_publish,--export=vm_sources_reset
WASM_FLAGS += -Wl,--export=vm_source_versions_start,--export=vm_source_stamp
WASM_FLAGS += -Wl,--export=vm_source_capacity,--export=vm_source_metadata_bytes
WASM_FLAGS += -Wl,--export=vm_entry_abi
WASM_FLAGS += -Wl,--export=vm_memory_features
WASM_FLAGS += -Wl,--export=vm_live_tick,--export=vm_live_resume,--export=vm_live_publish
WASM_FLAGS += -Wl,--export=vm_live_compile_limit,--export=vm_live_demand_pop,--export=vm_live_phase
WASM_FLAGS += -Wl,--export=vm_source_demands,--export=vm_source_admissions,--export=vm_run_interrupted
WASM_FLAGS += -Wl,--export=vm_source_demand_banks,--export=vm_source_demand_word
WASM_FLAGS += -Wl,--export=vm_source_demand_groups,--export=vm_source_demand_group
WASM_FLAGS += -Wl,--export=vm_run_source
WASM_FLAGS += -Wl,--export=vm_directory_bind,--export=vm_directory_query,--export=vm_directory_request
WASM_FLAGS += -Wl,--export=vm_directory_node_commit,--export=vm_directory_object_commit
WASM_FLAGS += -Wl,--export=vm_directory_cancel_request,--export=vm_directory_status
WASM_FLAGS += -Wl,--export=vm_directory_module_plan,--export=vm_directory_source_publish
WASM_FLAGS += -Wl,--export=vm_directory_image_source_bind,--export=vm_directory_image_plan,--export=vm_directory_image_publish
WASM_FLAGS += -Wl,--export=vm_directory_image_select
WASM_FLAGS += -Wl,--export=vm_floating_wait
WASM_FLAGS += -Wl,--export=vm_checkpoint
SOURCES := wasm/entry.c \
  core/resource.c \
  core/memory.c \
  core/mmu.c \
  core/boot-acpi.c \
  core/boot.c \
  core/supply.c \
  core/execution.c \
  core/segments.c \
  core/tables.c \
  core/control.c \
  core/registers.c \
  core/msr.c \
  core/debug.c \
  core/exception.c \
  core/interrupt.c \
  core/source.c \
  core/clock.c \
  core/pit.c \
  core/pic.c \
  core/rtc.c \
  core/uart.c \
  core/console.c \
  core/io.c \
  core/system.c \
  core/source-banks.c \
  core/descriptor.c \
  core/transfer.c \
  core/directory.c \
  core/module.c \
  core/dma.c \
  core/virtio.c \
  core/network.c \
  core/block.c \
  ../artifact/src/index.c \
  ../artifact/src/object.c \
  ../artifact/src/resource.c \
  ../support/src/sha256.c
HEADERS := ../artifact/include/artifact/index.h \
  ../artifact/include/artifact/object.h \
  ../artifact/include/artifact/resource.h \
  ../machine-abi/include/machine/activity.h \
  ../machine-abi/include/machine/control.h \
  ../machine-abi/include/machine/entry.h \
  ../machine-abi/include/machine/exception.h \
  ../machine-abi/include/machine/io.h \
  ../machine-abi/include/machine/memory.h \
  ../machine-abi/include/machine/module.h \
  ../machine-abi/include/machine/msr.h \
  ../machine-abi/include/machine/result.h \
  ../machine-abi/include/machine/segments.h \
  ../machine-abi/include/machine/state.h \
  ../machine-abi/include/machine/system.h \
  ../support/include/support/checked.h \
  ../support/include/support/sha256.h \
  ../support/include/support/types.h \
  ../vm/core/boot-acpi.h \
  ../vm/core/clock-internal.h \
  ../vm/core/memory-internal.h \
  ../vm/core/segments-internal.h \
  ../vm/core/virtio-internal.h \
  ../vm/include/vm/block.h \
  ../vm/include/vm/boot.h \
  ../vm/include/vm/clock.h \
  ../vm/include/vm/console.h \
  ../vm/include/vm/control.h \
  ../vm/include/vm/debug.h \
  ../vm/include/vm/directory.h \
  ../vm/include/vm/dma.h \
  ../vm/include/vm/exception.h \
  ../vm/include/vm/execution.h \
  ../vm/include/vm/interrupt.h \
  ../vm/include/vm/io.h \
  ../vm/include/vm/memory.h \
  ../vm/include/vm/mmu.h \
  ../vm/include/vm/module.h \
  ../vm/include/vm/msr.h \
  ../vm/include/vm/network.h \
  ../vm/include/vm/pic.h \
  ../vm/include/vm/pit.h \
  ../vm/include/vm/registers.h \
  ../vm/include/vm/resource.h \
  ../vm/include/vm/rtc.h \
  ../vm/include/vm/segments.h \
  ../vm/include/vm/source-banks.h \
  ../vm/include/vm/source.h \
  ../vm/include/vm/supply.h \
  ../vm/include/vm/system.h \
  ../vm/include/vm/tables.h \
  ../vm/include/vm/uart.h \
  ../vm/include/vm/virtio.h
.PHONY: wasm check
wasm: $(WASM_OUTPUT)
check: $(IO_TEST) $(RESIDENT_TEST) $(VIRTQUEUE_TEST)
	"$(IO_TEST)"
	"$(RESIDENT_TEST)"
	"$(VIRTQUEUE_TEST)"
$(WASM_OUTPUT): $(SOURCES) $(HEADERS) Makefile
	mkdir -p "$(dir $@)"
	"$(WASM_CC)" $(WASM_FLAGS) $(WARN) $(INCLUDES) $(SOURCES) -o "$@.tmp"
	mv "$@.tmp" "$@"
$(IO_TEST): check/io.c $(filter-out wasm/entry.c,$(SOURCES)) $(HEADERS) Makefile
	mkdir -p "$(dir $@)"
	"$(CC)" -O2 $(WARN) $(INCLUDES) check/io.c $(filter-out wasm/entry.c,$(SOURCES)) -o "$@.tmp"
	mv "$@.tmp" "$@"
$(RESIDENT_TEST): check/resident.c core/memory.c $(HEADERS) Makefile
	mkdir -p "$(dir $@)"
	"$(CC)" -O2 $(WARN) $(INCLUDES) $< core/memory.c -o "$@.tmp"
	mv "$@.tmp" "$@"
$(VIRTQUEUE_TEST): check/virtqueue.c $(filter-out wasm/entry.c,$(SOURCES)) $(HEADERS) Makefile
	mkdir -p "$(dir $@)"
	"$(CC)" -O2 $(WARN) $(INCLUDES) $< $(filter-out wasm/entry.c,$(SOURCES)) -o "$@.tmp"
	mv "$@.tmp" "$@"
