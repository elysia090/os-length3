COZAIC ?= cozaic
CC ?= cc
.PHONY: all
all: app

app: main.o other.o driver.o
	$(CC) $(LINK_FLAGS) -o $@ $^

main.o: main.c
	$(COZAIC) -c $< -o $@ -MMD -MF main.d

other.o: other.c
	$(COZAIC) -c $< -o $@ -MMD

driver.o: driver.c
	$(CC) -c $< -o $@

-include main.d other.d
