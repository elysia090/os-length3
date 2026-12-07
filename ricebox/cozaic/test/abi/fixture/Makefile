COZAIC ?= cozaic
CC ?= cc
CFLAGS ?= -std=c17 -O2 -Wall -Wextra -Werror
OUT ?= build

.PHONY: all header
all: $(OUT)/mixed
header: $(OUT)/header-example

$(OUT):
	mkdir -p $@

$(OUT)/core.o: core.c | $(OUT)
	$(COZAIC) -c $< -o $@ -MMD -MF $(OUT)/core.d

$(OUT)/peer.o: peer.c | $(OUT)
	$(COZAIC) -c $< -o $@ -MMD

$(OUT)/header.o: header.c | $(OUT)
	$(COZAIC) -c $< -o $@ -MMD -MF $(OUT)/header.d

$(OUT)/driver.o: driver.c | $(OUT)
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/abi.o: abi.c | $(OUT)
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/align.o: align.S | $(OUT)
	$(CC) -c $< -o $@

$(OUT)/header-driver.o: header-driver.c | $(OUT)
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/mixed: $(OUT)/driver.o $(OUT)/abi.o $(OUT)/align.o $(OUT)/core.o $(OUT)/peer.o
	$(CC) $(LDFLAGS) -o $@ $^

$(OUT)/header-example: $(OUT)/header-driver.o $(OUT)/header.o
	$(CC) $(LDFLAGS) -o $@ $^

-include $(OUT)/core.d $(OUT)/peer.d $(OUT)/header.d
