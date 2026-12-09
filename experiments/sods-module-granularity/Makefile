WASM_CC ?= clang
WASM_FLAGS ?= -O2 -ffreestanding
NODE ?= node
AS ?= as
LD ?= ld

OUTPUT := .build
WASM_LINK := --target=wasm32-unknown-unknown -nostdlib -Wl,--no-entry -Wl,--strip-all
RUNNER := runner_exec.c runner_sys.c jit_emit.c

.PHONY: all test
all: $(OUTPUT)/rules.wasm $(OUTPUT)/paged_vm.wasm $(OUTPUT)/runner.wasm \
     $(OUTPUT)/x86_oracle.elf $(OUTPUT)/hot_loop.elf $(OUTPUT)/cold_indirect.elf

$(OUTPUT):
	mkdir -p $@

$(OUTPUT)/rules.wasm: rules.c x86_pic.c proto.h | $(OUTPUT)
	$(WASM_CC) $(WASM_FLAGS) $(WASM_LINK) rules.c x86_pic.c -o $@

$(OUTPUT)/paged_vm.wasm: paged_vm.c proto.h | $(OUTPUT)
	$(WASM_CC) $(WASM_FLAGS) $(WASM_LINK) paged_vm.c -o $@

$(OUTPUT)/runner.wasm: $(RUNNER) runner.h proto.h Makefile | $(OUTPUT)
	$(WASM_CC) $(WASM_FLAGS) $(WASM_LINK) -Wl,--export-table,--growable-table $(RUNNER) -o $@

$(OUTPUT)/%.elf: %.S | $(OUTPUT)
	$(AS) --64 -o $(OUTPUT)/$*.o $<
	$(LD) -static --no-dynamic-linker -Ttext=0x401000 -z max-page-size=4096 -o $@ $(OUTPUT)/$*.o

test: all
	$(NODE) native_diff.test.mjs
	$(NODE) proof_witnesses.test.mjs
	$(NODE) tier1_adversarial.test.mjs
