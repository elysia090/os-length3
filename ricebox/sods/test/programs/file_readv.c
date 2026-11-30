// A regular-file readv imports its iovec array before any output, even if
// one destination is the next descriptor's bytes.
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <unistd.h>

int main(void) {
  unsigned char data[17] = {0};
  data[16] = 'x';
  int fd = memfd_create("readv", 0);
  if (fd < 0 || write(fd, data, sizeof data) != sizeof data ||
      lseek(fd, 0, SEEK_SET) != 0) return 1;

  unsigned char last = 0;
  struct iovec v[2];
  v[0] = (struct iovec){v + 1, sizeof v[1]};
  v[1] = (struct iovec){&last, 1};
  if (preadv(fd, v, 2, 0) != 17 || last != 'x' ||
      lseek(fd, 0, SEEK_CUR) != 0) return 2;

  last = 0;
  v[0] = (struct iovec){v + 1, sizeof v[1]};
  v[1] = (struct iovec){&last, 1};
  if (readv(fd, v, 2) != 17 || last != 'x' ||
      lseek(fd, 0, SEEK_CUR) != 17) return 3;

  last = 0;
  v[0] = (struct iovec){&last, 1};
  v[1] = (struct iovec){&last, (size_t)-1};
  if (preadv(fd, v, 2, 16) != -1 || errno != EINVAL || last != 0)
    return 4;
  if (close(fd)) return 5;
  puts("file readv imports descriptors before output");
  return 0;
}
