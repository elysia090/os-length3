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

# Exact source and ABI of the unmodified production compiler (PR #246).
COZAIC_PIN := 82c271bc4f9abb0936c221f2aa75d801c13281dc
COZAIC_TREE := 676fcc7b8056c85a3fd4c58634d112fcad22fb76
COZAIC_REPO ?= $(abspath ../..)
COZAIC_SRC := $(BUILD)/cozaic-$(COZAIC_PIN)
$(COZAIC_SRC)/.ready: Makefile | $(BUILD)
	@test "$$(git -C "$(COZAIC_REPO)" rev-parse --verify "$(COZAIC_PIN):ricebox/cozaic/src")" = "$(COZAIC_TREE)" || { echo "missing or wrong Cozaic source tree; see README.md" >&2; exit 1; }
	git -C "$(COZAIC_REPO)" archive -o "$(abspath $(BUILD))/cozaic.tar" $(COZAIC_PIN):ricebox/cozaic/src
	mkdir -p $(COZAIC_SRC)
	tar -xf $(BUILD)/cozaic.tar -C $(COZAIC_SRC)
	test -f $(COZAIC_SRC)/compiler/c-to-elf.c
	touch $@

$(BUILD)/cozaic-core.o: $(COZAIC_SRC)/.ready
	$(CLANG) $(filter-out -mno-sse,$(CFLAGS_PE)) -mno-stack-arg-probe \
	    -c $(COZAIC_SRC)/compiler/c-to-elf.c -o $@

$(BUILD)/cozaic-host.o: cozaic.c platform.h $(COZAIC_SRC)/.ready
	$(CLANG) $(CFLAGS_PE) -I$(COZAIC_SRC) -c $< -o $@

$(BUILD)/machine-cozaic.o: machine.c platform.h uefi.h boot.h | $(BUILD)
	$(CLANG) $(CFLAGS_PE) -DRICEBOX_COZAIC -c $< -o $@

$(BUILD)/enter-cozaic.o: enter.S | $(BUILD)
	$(CLANG) --target=x86_64-w64-mingw32 -DRICEBOX_COZAIC -c $< -o $@

$(BUILD)/cozaic.EFI: $(addprefix $(BUILD)/,main.o boot.o enter-cozaic.o machine-cozaic.o platform.o cozaic-core.o cozaic-host.o)
	$(PE_LD) -mi386pep --subsystem 10 --entry efi_main --image-base 0x100000 \
	    --no-insert-timestamp -o $@ $^

workload: $(BUILD)/cozaic.EFI

.PHONY: workload
check-workload: workload
	python3 -B test/cozaic_vm.py $(BUILD)/cozaic.EFI

.PHONY: check-workload
