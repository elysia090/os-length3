CLANG ?= clang
PE_LD ?= ld
HOST_CC ?= cc
BUILD ?= out
CFLAGS_PE := --target=x86_64-w64-mingw32 -std=c11 -Os -Wall -Wextra -Werror \
	-ffreestanding -fno-builtin -fno-stack-protector -mno-red-zone -mno-sse \
	-fno-asynchronous-unwind-tables -fno-unwind-tables
objects := $(addprefix $(BUILD)/,main.o boot.o enter.o machine.o platform.o)

all: $(BUILD)/BOOTX64.EFI

$(BUILD):
	mkdir -p $@

$(BUILD)/%.o: %.c uefi.h boot.h platform.h | $(BUILD)
	$(CLANG) $(CFLAGS_PE) -c $< -o $@

$(BUILD)/enter.o: enter.S | $(BUILD)
	$(CLANG) --target=x86_64-w64-mingw32 -c $< -o $@

$(BUILD)/BOOTX64.EFI: $(objects)
	$(PE_LD) -mi386pep --subsystem 10 --entry efi_main --image-base 0x100000 \
	    --no-insert-timestamp -o $@ $(objects)

$(BUILD)/boot-test: test/boot.c boot.c boot.h uefi.h | $(BUILD)
	$(HOST_CC) -std=c11 -Wall -Wextra -Werror -I. test/boot.c boot.c -o $@

$(BUILD)/arena-test: test/arena.c platform.h | $(BUILD)
	$(HOST_CC) -std=c11 -Wall -Wextra -Werror -I. $< -o $@

check: $(BUILD)/boot-test $(BUILD)/arena-test
	$(BUILD)/boot-test
	$(BUILD)/arena-test

smoke: all
	python3 test/boot_vm.py $(BUILD)/BOOTX64.EFI

.PHONY: all check smoke
