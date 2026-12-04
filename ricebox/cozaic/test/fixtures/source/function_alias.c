#include "local/function_alias.h"
int function_alias_valid(int n) { return cap_valid(n); }
int function_alias_value(void) { return ECHO(CAP_LAST_CAP); }
int function_alias_empty(void) { return ADD_EMPTY(5, EMPTY_ALIAS); }
