#include "local/callable_alias.h"
/* Scalar stand-ins for the two calls, not OpenSSL ABI declarations. */
int EVP_MD_CTX_get0_md(int);
int EVP_MD_get_type(int);
int EVP_MD_get_block_size(int);
int callable_alias_direct(int key) { return EVP_MD_CTX_type(key); }
int callable_alias_body(int key) { return CALL_TYPE(key); }
