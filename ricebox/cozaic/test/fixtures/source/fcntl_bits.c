#include "local/fcntl_bits.h"
int fcntl_directory_flags(void) {return O_DIRECTORY | O_CLOEXEC;}
int fcntl_getfd_request(void) {return F_GETFD;}
int fcntl_nonblocking(void) {return O_NDELAY == 04000;}
int fcntl_directory_mode(unsigned mode) {return (mode & 0170000) == 0040000;}
unsigned fcntl_uint_max(void) {return 037777777777;}
int fcntl_literal_types(void) {
    return (-1 < 017777777777) + 2 * (-1 < 020000000000) + 4 * (-1 < 017777777777u);
}
