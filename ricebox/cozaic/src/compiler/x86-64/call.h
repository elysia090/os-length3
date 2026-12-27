#ifndef COZAIC_X86_64_CALL_H
#define COZAIC_X86_64_CALL_H

#include "operand.h"
#include "../symbol.h"
#include "../tree.h"

/* Functions that a compiler run-time library provides. */
enum RuntimeSymbol {
    RUNTIME_TLS,
    RUNTIME_MULSC3,
    RUNTIME_MULDC3,
    RUNTIME_MULXC3,
    RUNTIME_DIVSC3,
    RUNTIME_DIVDC3,
    RUNTIME_DIVXC3,
    RUNTIME_ATOMIC_LOAD,
    RUNTIME_ATOMIC_STORE,
    RUNTIME_ATOMIC_EXCHANGE,
    RUNTIME_ATOMIC_COMPARE,
    RUNTIME_SYMBOLS
};
typedef struct {
    const U8 *text;
    U32 length;
} RuntimeName;
extern const RuntimeName runtime_names[RUNTIME_SYMBOLS];
extern U32 tls_model, runtime_called;

/* The System V calling convention. Arguments carry the type in which
 * they are passed; every operand given is released. */
enum CalleeKind { CALL_FUNCTION, CALL_RUNTIME, CALL_POINTER };
typedef struct {
    enum CalleeKind kind;
    U32 symbol;
    Operand pointer;
} Callee;
Operand call(Callee callee, U32 result, Operand *arguments, U32 count, int counts_vectors);
Operand call_runtime(U32 symbol, U32 result, Operand *arguments, U32 count);
Operand thread_local_address(U32 symbol);
Operand function_address(U32 symbol);

/* The type in which argument `index` of a call node travels. */
U32 argument_type(const Node *call, U32 argument, U32 index);
int arrival_registers(const Fn *f, const Signature *signature, U8 *registers);
void receive_parameters(const Fn *f, const Signature *signature);
void leave_with(Operand value); /* move a result to where the caller expects it */
extern U32 outgoing_bytes;      /* the largest stack argument area of the function */

void start_variadic(Operand list);
Operand next_variadic(Operand list, U32 type);

#endif
