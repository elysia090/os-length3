// Ordinary freestanding Linux C. Two unchanged arguments identify the program
// and our per-run text. Only the caller's argv differs, never this source file.
static const unsigned char error[] = {255, 0};
static long raw(long n, long fd, const void *p, long size) {
    __asm__ volatile ("syscall" : "+a"(n) : "D"(fd), "S"(p), "d"(size) : "rcx", "r11", "memory");
    return n;
}
__attribute__((used, noreturn)) static void command(const char *text) {
    if (!text) { raw(60, 99, 0, 0); __builtin_unreachable(); }
    raw(1, 2, error, sizeof(error)); raw(1, 1, text, 16);
    raw(60, 37, 0, 0); __builtin_unreachable();
}
__asm__(".text\n.global _start\n_start: mov 16(%rsp),%rdi\ncall command\n");
