/* A box's program that does nothing (and has the frame a stack protector guards, which build.sh looks for). */
#define UNIT "nothing"
#include "../../toolchain/sys.h"
__attribute__((noinline)) static int main_(int argc, char **argv, char **envp) {
  volatile char frame[16] = {0};
  (void)argc; (void)argv; (void)envp;
  return frame[0];
}
