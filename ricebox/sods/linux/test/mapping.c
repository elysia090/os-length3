// SPDX-License-Identifier: GPL-2.0-only
/* Run under the guest's Debian glibc with the cc layer. */
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

enum { P = 4096, PMD = 2 << 20 };

static void check_fault(volatile unsigned char *p, int sig)
{
	pid_t child = fork();
	int status;

	assert(child >= 0);
	if (!child) {
		(void)*p;
		_exit(1);
	}
	assert(waitpid(child, &status, 0) == child);
	assert(WIFSIGNALED(status) && WTERMSIG(status) == sig);
}

static void check_private(void)
{
	volatile unsigned char stack[48 * P];
	unsigned char *heap = sbrk(20 * P);
	assert(heap != (void *)-1);
	for (int i = 0; i < 20; i++) {
		assert(!heap[i * P]);
		heap[i * P] = i + 1;
		stack[i * 2 * P] = i + 2;
	}
	pid_t pid = fork();
	assert(pid >= 0);
	if (!pid) {
		for (int i = 0; i < 20; i++) {
			assert(heap[i * P] == i + 1 && stack[i * 2 * P] == i + 2);
			heap[i * P] = stack[i * 2 * P] = 42;
		}
		_exit(0);
	}
	int status;
	assert(waitpid(pid, &status, 0) == pid && !status);
	for (int i = 0; i < 20; i++)
		assert(heap[i * P] == i + 1 && stack[i * 2 * P] == i + 2);
}

int main(void)
{
	int fd = open("/usr/bin/bash", O_RDONLY);
	struct stat st;
	unsigned char original[24 * P];
	size_t n = sizeof(original);

	assert(fd >= 0 && !fstat(fd, &st));
	assert(pread(fd, original, n, 3 * P) == (ssize_t)n);

	/* Cross a PTE-table boundary at a nonzero file offset. */
	unsigned char *r = mmap(NULL, 3 * PMD, PROT_NONE,
			       MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	assert(r != MAP_FAILED);
	uintptr_t boundary = ((uintptr_t)r + 2 * PMD) & ~(uintptr_t)(PMD - 1);
	unsigned char *p = (unsigned char *)boundary - 5 * P;
	assert(mmap(p, n, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_FIXED,
		    fd, 3 * P) == p);
	p[P] = original[P] ^ 1;
	assert(p[5 * P] == original[5 * P]);
	if (madvise(p + 2 * P, P, MADV_DONTNEED) < 0) {
		/* tinyconfig can omit the advice syscalls. Remap just this page. */
		assert(errno == ENOSYS);
		assert(mmap(p + 2 * P, P, PROT_READ | PROT_WRITE,
			    MAP_PRIVATE | MAP_FIXED, fd, 5 * P) == p + 2 * P);
	}
	assert(p[2 * P] == original[2 * P]);
	assert(p[P] == (original[P] ^ 1));
	assert(!mprotect(p + 8 * P, P, PROT_NONE));
	check_fault(p + 8 * P, SIGSEGV);
	assert(!mprotect(p + 8 * P, P, PROT_READ));
	for (size_t i = 0; i < n; i += P)
		assert(p[i] == (original[i] ^ (i == P)));
	assert(!munmap(r, 3 * PMD));

	/* A final partial page has zero padding. The next page faults. */
	off_t offset = (st.st_size - 1) & ~(off_t)(P - 1);
	p = mmap(NULL, 2 * P, PROT_READ, MAP_SHARED, fd, offset);
	assert(p != MAP_FAILED);
	assert(mprotect(p, 2 * P, PROT_READ | PROT_WRITE) == -1);
	unsigned char last;
	assert(pread(fd, &last, 1, st.st_size - 1) == 1);
	assert(p[st.st_size - offset - 1] == last);
	for (size_t i = st.st_size - offset; i < P; i++)
		assert(!p[i]);
	check_fault(p + P, SIGBUS);
	assert(!munmap(p, 2 * P));
	close(fd);
	check_private();
	puts("mappings ok");
}
