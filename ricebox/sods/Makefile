WASM_CC ?= clang
NODE ?= node
BUILD ?= $(abspath ../../target/sods)
WASMFLAGS = --target=wasm32 -std=c11 -Os -nostdlib -ffreestanding -fno-builtin -Wall -Wextra -Werror
LINKFLAGS = -Wl,--no-entry,--export-memory,--strip-all
SOURCES = src/elf.c src/x86.c src/module.c src/starts.c src/translate.c

.PHONY: check clean
$(BUILD)/sods.wasm: $(SOURCES) src/translate.h
	mkdir -p $(BUILD)
	$(WASM_CC) $(WASMFLAGS) $(SOURCES) $(LINKFLAGS) -o $@

check: $(BUILD)/sods.wasm
	SODS_WASM="$(abspath $<)" $(NODE) --test test/elf.test.mjs

clean:
	$(RM) $(BUILD)/sods.wasm
