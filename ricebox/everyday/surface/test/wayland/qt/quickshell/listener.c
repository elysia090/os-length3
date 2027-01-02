#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
#include "presenter.h"

/* SOCKET OUT [PROGRAM ARGUMENT...]. The client finds this socket by its path. A program given is that client: it is
 * started once the socket listens, without this one's input, and has to end well. */
int main(int argc, char **argv) {
    if (argc < 3) return 2;
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    size_t length = strlen(argv[1]) + 1;
    if (length > sizeof address.sun_path) return 2;
    memcpy(address.sun_path, argv[1], length);
    int listener = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (listener < 0) { perror("socket"); return 3; }
    if (bind(listener, (struct sockaddr *)&address, offsetof(struct sockaddr_un, sun_path) + length) < 0 ||
        listen(listener, 1) < 0) {
        perror("Wayland listener");
        close(listener);
        return 4;
    }
    puts("WAYLAND_LISTENER_READY");
    fflush(stdout);
    pid_t program = 0;
    if (argc > 3) {
        program = fork();
        if (program < 0) { perror("fork"); return 6; }
        if (!program) {
            close(STDIN_FILENO);
            execv(argv[3], argv + 3);
            perror(argv[3]);
            _exit(127);
        }
    }
    int client = accept4(listener, NULL, NULL, SOCK_CLOEXEC);
    close(listener);
    if (client < 0) { perror("accept4"); return 5; }
    int served = guest_wayland_server(client, argv[2]), status = 0;
    if (program && (waitpid(program, &status, 0) != program || status)) {
        fprintf(stderr, "Wayland client status %d\n", status);
        return 7;
    }
    return served;
}
