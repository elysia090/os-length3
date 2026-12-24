// SPDX-License-Identifier: GPL-2.0-only
/* One host endpoint per VM. No tty, userspace shim, or extra open in PID 1. */
#include <linux/anon_inodes.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/init_syscalls.h>
#include <linux/io.h>
#include <linux/mutex.h>
#include <linux/panic_notifier.h>
#include <linux/poll.h>
#include <linux/random.h>
#include <linux/uio.h>
#include "sods_vmio.h"

struct vm_io *sods_io;
static struct mutex locks[3];

static void __noreturn finish(int state, int status)
{
	WRITE_ONCE(sods_io->ctl.wait_status, status);
	smp_store_release(&sods_io->ctl.state, state);
	outb(1, VM_END);
	for (;;)
		asm volatile("cli; hlt");
}

void __noreturn sods_finish(int status);
void __noreturn sods_finish(int status)
{
	if (!sods_io)
		panic("no shared I/O");
	finish(VM_DONE, status);
}

static int on_panic(struct notifier_block *nb, unsigned long ev, void *msg)
{
	struct vm_ring *r = &sods_io->ctl.ring[2];
	u32 n = READ_ONCE(r->head), free = VM_PAGE - (n - READ_ONCE(r->tail));
	const char *p = msg;

	while (free && free <= VM_PAGE && p && *p) {
		sods_io->data[2][n++ % VM_PAGE] = *p++;
		free--;
	}
	smp_store_release(&r->head, n);
	finish(VM_PANIC, 0);
}

static void take_seed(void)
{
	struct vm_control *c = &sods_io->ctl;

	add_vmfork_randomness(c->seed, sizeof(c->seed));
	memzero_explicit(c->seed, sizeof(c->seed));
}

static struct notifier_block panic_report = { .notifier_call = on_panic };

static int __init setup_io(void)
{
	struct vm_control *c;
	int i;

	BUILD_BUG_ON(sizeof(struct vm_io) != 4 * VM_PAGE);
	sods_io = memremap(VM_IO_GPA, sizeof(*sods_io), MEMREMAP_WB);
	if (!sods_io)
		panic("missing shared I/O");
	c = &sods_io->ctl;
	if (c->magic != VM_MAGIC || c->version != VM_VERSION || c->mode != VM_BATCH)
		panic("bad shared I/O version");
	atomic_notifier_chain_register(&panic_notifier_list, &panic_report);
	for (i = 0; i < 3; i++)
		mutex_init(&locks[i]);
	return 0;
}
device_initcall(setup_io);

/* A prepared machine is copied here, before the program can observe its
 * input. The copy resumes after OUT with the input and a fresh seed. */
static void await_input(void)
{
	struct vm_control *c = &sods_io->ctl;

	if (!READ_ONCE(c->ring[0].deferred))
		return;
	outb(1, VM_READY_PORT);
	barrier();
	take_seed();
}

/* Batch input is final, output is consumed after the machine stops. */
static __poll_t io_poll(struct file *file, poll_table *pt)
{
	int fd = (long)file->private_data;
	struct vm_ring *r = &sods_io->ctl.ring[fd];

	if (fd)
		return READ_ONCE(r->head) < VM_PAGE ? EPOLLOUT | EPOLLWRNORM : EPOLLERR;
	await_input();
	return READ_ONCE(r->tail) < r->head ? EPOLLIN | EPOLLRDNORM | EPOLLHUP : EPOLLHUP;
}

static ssize_t transfer(struct kiocb *iocb, struct iov_iter *iter)
{
	struct file *file = iocb->ki_filp;
	int fd = (long)file->private_data;
	struct vm_ring *r = &sods_io->ctl.ring[fd];
	u32 *own = fd ? &r->head : &r->tail;
	u32 pos, len, used, off;
	ssize_t ret;
	u8 *buf;

	if (!iov_iter_count(iter))
		return 0;
	if (mutex_lock_interruptible(&locks[fd]))
		return -ERESTARTSYS;
	if (!fd)
		await_input();
	used = smp_load_acquire(&r->head) - smp_load_acquire(&r->tail);
	ret = -EIO;
	if (used > VM_PAGE)
		goto out;
	len = fd ? VM_PAGE - used : used;
	if (!len) {
		ret = fd ? -ENOSPC : 0;
		if (fd)
			WRITE_ONCE(sods_io->ctl.overflow, 1);
		goto out;
	}
	pos = READ_ONCE(*own);
	off = pos % VM_PAGE;
	buf = sods_io->data[fd] + off;
	len = min(len, VM_PAGE - off);
	ret = fd ? copy_from_iter(buf, len, iter) : copy_to_iter(buf, len, iter);
	if (!ret) {
		ret = -EFAULT;
		goto out;
	}
	smp_store_release(own, pos + ret);
out:
	mutex_unlock(&locks[fd]);
	return ret;
}

static const struct file_operations io_ops = {
	.read_iter = transfer,
	.write_iter = transfer,
	.poll = io_poll,
};

static ssize_t read_args(struct file *file, char __user *buf, size_t n, loff_t *pos)
{
	struct vm_control *c = &sods_io->ctl;

	/* PID 1 reads its single request after mounting the filesystems.
	 * The checkpoint belongs to this read, before any request bytes. */
	if (!*pos && n) {
		outb(1, VM_READY_PORT);
		barrier();
		if (!READ_ONCE(c->args_size))
			return -EINVAL;
		take_seed();
	}
	if (c->args_size > sizeof(c->args))
		return -EINVAL;
	return simple_read_from_buffer(buf, n, pos, c->args, c->args_size);
}

static const struct file_operations args_ops = { .read = read_args };

void __init sods_stdio(void);
void __init sods_stdio(void)
{
	int i;

	for (i = 0; i < 4; i++) {
		const struct file_operations *ops = i == 3 ? &args_ops : &io_ops;
		struct file *f = anon_inode_getfile("[sods]", ops, (void *)(long)i,
						    i == 1 || i == 2 ? O_WRONLY : O_RDONLY);

		if (IS_ERR(f) || init_dup(f))
			panic("cannot install fd %d", i);
		fput(f);
	}
}
