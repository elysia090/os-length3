#include "local/signed_group.h"
int signed_group_err(void) { return NEGATIVE_PICK(NEGATIVE_ALIAS); }
int signed_group_bad_argument(void) { return E_BAD_ARGUMENT; }
int signed_group_case(void) { return NEGATIVE_CASE; }
unsigned signed_group_unsigned(void) { return NEGATIVE_UNSIGNED; }
