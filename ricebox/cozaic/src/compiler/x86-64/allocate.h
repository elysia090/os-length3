#ifndef COZAIC_X86_64_ALLOCATE_H
#define COZAIC_X86_64_ALLOCATE_H

#include "../base.h"
#include "../scope.h"

/* What one walk over a function's tree learns before any code exists. */
typedef struct {
    U32 calls;   /* call instructions, including run-time library calls */
    U32 saved;   /* callee-saved registers holding variables, one bit each */
    int dynamic; /* the stack pointer moves inside the body */
    int crowded; /* some expression needs all temporaries at once */
} FunctionShape;
extern FunctionShape shape;

/* Decide where every local lives: r10, r11 and xmm8..15 for a scalar no
 * call sees alive, also r8 and r9 if the function calls nothing, rbx and
 * r12..15 for one worth a save, else the frame. */
void allocate_locals(U32 statements, U32 parameters);

/* Registers of vector variables are numbered from 16. */
enum { NO_HOME = 255 };

#endif
