#define CAP_CHECKPOINT_RESTORE 40
#define CAP_LAST_CAP CAP_CHECKPOINT_RESTORE
#define cap_valid(x) ((x) >= 0 && (x) <= CAP_LAST_CAP)
#define ECHO(x) x
#define FUNCTION_EMPTY
#define EMPTY_ALIAS FUNCTION_EMPTY
#define ADD_EMPTY(n, gap) (n gap + 7)
