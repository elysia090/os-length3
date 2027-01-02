// Instructions no processor has: each is a signal to the program that meets it, at the address of the instruction,
// and the program goes on where its handler sends it.
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

static sigjmp_buf back;
static const unsigned char *volatile at;
static void illegal(int n, siginfo_t *i, void *u) { (void)u; at = i->si_addr; siglongjmp(back, n); }

__attribute__((section(".text"), aligned(16))) static const unsigned char codes[][8] = {
  {0x0f, 0x0b, 0xc3}, {0x0f, 0x04, 0xc3}, {0x0f, 0xff, 0xc0, 0xc3}, {0x06, 0xc3}, {0x0f, 0xae, 0xc0, 0xc3},
};

int main(void) {
  struct sigaction sa = {.sa_sigaction = illegal, .sa_flags = SA_SIGINFO};
  sigaction(SIGILL, &sa, 0);
  sigaction(SIGSEGV, &sa, 0);
  for (unsigned i = 0; i < sizeof codes / sizeof *codes; i++) {
    int n = sigsetjmp(back, 1);
    if (!n) { ((void (*)(void))codes[i])(); printf("%u: ran\n", i); }
    else printf("%u: signal %d at its address %d\n", i, n, at == codes[i]);
  }
  signal(SIGILL, SIG_DFL);
  fflush(stdout);
  if (fork() == 0) { ((void (*)(void))codes[1])(); _exit(0); }
  int st;
  wait(&st);
  printf("unhandled: %d\n", WIFSIGNALED(st) ? WTERMSIG(st) : -1);
  return 0;
}
