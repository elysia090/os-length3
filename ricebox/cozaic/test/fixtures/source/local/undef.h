#undef VALUE // The interior slot is removed before the caller resumes.
#undef UNSET
int unexpanded(void) { int VALUE = 11; return VALUE; }
#define VALUE 13
