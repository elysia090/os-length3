#ifndef COZAIC_X86_64_ALLOCATE_H
#define COZAIC_X86_64_ALLOCATE_H

#include "../base.h"
#include "../scope.h"

/* What one walk over a function's tree learns before any code exists. */
typedef struct {
    U32 calls;     /* call instructions, including run-time library calls */
    U32 saved;     /* callee-saved registers holding variables, one bit each */
    U32 arguments; /* bytes of stack arguments that a call needs at most */
    int dynamic;   /* the stack pointer moves inside the body */
    int twice;     /* a call may return again when later code has run */
} FunctionShape;
extern FunctionShape shape;

/* Decide where every local lives: a scalar in a register that is free
 * wherever its value is alive, else the frame. A call destroys r10, r11 and
 * xmm8..15; rsi, rdi, r8 and r9 also serve temporaries, in the statements that
 * need them; rbx, rbp and r12..15 must be saved. A function that is `framed`
 * keeps rbp as its frame pointer. `arrivals` names the register that brings
 * each parameter. Every statement's `site` becomes its number. */
void allocate_locals(U32 statements, U32 parameters, const U8 *arrivals, int framed);
/* The temporaries of the statement numbered `at` are the registers that no
 * variable alive there occupies. */
void begin_statement(U32 at);

/* Registers of vector variables are numbered from 16. */
enum { NO_HOME = 255 };

#endif
