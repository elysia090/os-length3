#include <dlfcn.h>
#include <pthread.h>
#include <string.h>

typedef long (*Step)(long);
static Step step;

static void *check_loaded_thread(void *argument) {
    return step(5) == 30 && step(29) == 45 ? 0 : argument;
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    void *module = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!module) return 2;
    void *symbol = dlsym(module, "step");
    if (!symbol || sizeof step != sizeof symbol) return 3;
    memcpy(&step, &symbol, sizeof step);
    if (step(3) != 30) return 4;
    int token;
    pthread_t thread;
    void *result;
    if (pthread_create(&thread, 0, check_loaded_thread, &token) ||
        pthread_join(thread, &result)) return 5;
    if (result || step(0) != 39) return 6;
    return dlclose(module) != 0;
}
