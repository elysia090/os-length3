#include <pthread.h>

extern _Thread_local long counter;
long step(long);

static void *check_thread(void *argument) {
    if (counter != 15 || step(5) != 30 || counter != 22) return argument;
    if (step(29) != 45 || counter != 53) return argument;
    return 0;
}

int main(void) {
    int token;
    pthread_t a, b;
    if (step(3) != 30 || counter != 20) return 1;
    if (pthread_create(&a, 0, check_thread, &token) ||
        pthread_create(&b, 0, check_thread, &token)) return 2;
    void *a_result, *b_result;
    if (pthread_join(a, &a_result) || pthread_join(b, &b_result)) return 3;
    return a_result || b_result || counter != 20 || step(0) != 39;
}
