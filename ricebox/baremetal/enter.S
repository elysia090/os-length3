/* x64 Windows/UEFI ABI: RCX already holds the handoff; our own shadow space. */
.text
.globl enter_ricebox
enter_ricebox:
    cli
    movabsq $stack_end, %rsp
    andq $-16, %rsp
    subq $32, %rsp
    call ricebox_start
1:  hlt
    jmp 1b

.bss
.balign 16
#ifdef RICEBOX_COZAIC
    /* Recursive C parser; larger trusted workload profile, not the B1 footprint. */
    .skip 1048576
#else
    .skip 16384
#endif
stack_end:
