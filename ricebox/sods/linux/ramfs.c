// SPDX-License-Identifier: GPL-2.0-only
/* Flat, page-sized EROFS for one immutable E820 reservation. No block device. */
#include <linux/fs.h>
#include <linux/fs_types.h>
#include <linux/fs_context.h>
#include <linux/io.h>
#include <linux/magic.h>
#include <linux/mm.h>
#include <linux/pfn_t.h>
#include <linux/sizes.h>
#include <linux/slab.h>
#include <linux/uio.h>
#include "erofs/erofs_fs.h"
#include "sods_vmio.h"

extern struct vm_io *sods_io;
static const u8 *image;
static size_t length, meta;

static const void *slice(u64 pos, u64 n)
{
	return pos <= length && n <= length - pos ? image + pos : NULL;
}

static ssize_t read_file(struct kiocb *req, struct iov_iter *iter)
{
	struct inode *inode = file_inode(req->ki_filp);
	loff_t pos = req->ki_pos;
	size_t n;

	if (pos < 0)
		return -EINVAL;
	if (pos >= inode->i_size || !iov_iter_count(iter))
		return 0;
	n = copy_to_iter(inode->i_private + pos, inode->i_size - pos, iter);
	req->ki_pos += n;
	sods_io->ctl.reads += n;
	return n ? n : -EFAULT;
}

/* Fault around a touched address, in one aligned 64 KiB window. This
* stays within one PTE table, including for a split or unaligned VMA.
* No page table is built for unused ELF reservations or sparse holes.
*/
static vm_fault_t file_fault(struct vm_fault *vmf)
{
	struct vm_area_struct *vma = vmf->vma;
	struct inode *inode = file_inode(vma->vm_file);
	pgoff_t pages = DIV_ROUND_UP(inode->i_size, PAGE_SIZE);
	unsigned long base = ALIGN_DOWN(vmf->address, SZ_64K);
	unsigned long addr = max(base, vma->vm_start);
	unsigned long end, pfn, installed = 0;
	vm_fault_t result = VM_FAULT_NOPAGE;
	spinlock_t *ptl;
	pte_t *first, *pte;

	BUILD_BUG_ON(SZ_64K > PMD_SIZE);
	if (vmf->pgoff >= pages)
		return VM_FAULT_SIGBUS;
	sods_io->ctl.faults++;
	pages = min(vma_pages(vma), pages - vma->vm_pgoff);
	end = min(base + SZ_64K, vma->vm_start + (pages << PAGE_SHIFT));
	pfn = PHYS_PFN(VM_ROOT + ((const u8 *)inode->i_private - image))
		+ vma->vm_pgoff + ((addr - vma->vm_start) >> PAGE_SHIFT);

	first = pte_alloc_map_lock(vma->vm_mm, vmf->pmd, addr, &ptl);
	if (!first)
		return VM_FAULT_OOM;
	for (pte = first; addr < end; addr += PAGE_SIZE, ++pte, ++pfn) {
		pgprot_t prot = vma->vm_page_prot;

		/* A neighbour may already hold an anonymous COW page. */
		if (!pte_none(ptep_get(pte)))
			continue;
		track_pfn_insert(vma, &prot, __pfn_to_pfn_t(pfn, PFN_DEV | PFN_SPECIAL));
		if (pfn_valid(pfn) || !pfn_modify_allowed(pfn, prot)) {
			if (addr == vmf->address)
				result = VM_FAULT_SIGBUS;
			continue;
		}
		set_pte_at(vma->vm_mm, addr, pte, pte_mkspecial(pfn_pte(pfn, prot)));
		update_mmu_cache(vma, addr, pte);
		installed++;
	}
	pte_unmap_unlock(first, ptl);
	sods_io->ctl.populated += installed;
	return result;
}

static const struct vm_operations_struct map_ops = { .fault = file_fault };

static int map_file(struct file *file, struct vm_area_struct *vma)
{
	/* Private mappings retain VM_MAYWRITE. An initial write faults again
	 * against the read-only special PTE and Linux makes an anonymous copy. */
	if (vma->vm_flags & VM_SHARED) {
		if (vma->vm_flags & VM_WRITE)
			return -EROFS;
		vm_flags_clear(vma, VM_MAYWRITE);
	}
	vm_flags_set(vma, VM_MIXEDMAP | VM_DONTEXPAND | VM_DONTDUMP);
	vma->vm_ops = &map_ops;
	return 0;
}

static const struct file_operations file_ops = {
	.read_iter = read_file,
	.llseek = generic_file_llseek,
	.mmap = map_file,
	.splice_read = copy_splice_read,
};

static const char *read_link(struct dentry *d, struct inode *inode,
			     struct delayed_call *done)
{
	char *s;

	if (!d)
		return ERR_PTR(-ECHILD);
	s = kmemdup_nul(inode->i_private, inode->i_size, GFP_KERNEL);
	if (!s)
		return ERR_PTR(-ENOMEM);
	set_delayed_call(done, kfree_link, s);
	return s;
}

static const struct inode_operations link_ops = { .get_link = read_link };
static struct inode *get_node(struct super_block *sb, u64 nid);

/* Each directory block begins with an array of dirents followed by names.
 * The final partial block can live next to the inode. */
static int walk(struct inode *dir, struct dir_context *ctx,
		const struct qstr *key, u64 *nid)
{
	const struct erofs_inode_compact *hdr = (void *)(image + meta + dir->i_ino * 32);
	unsigned int fmt = le16_to_cpu(hdr->i_format);
	loff_t pos = ctx ? ctx->pos : 0;

	while (pos < dir->i_size) {
		u64 off = pos & PAGE_MASK;
		u32 len = min_t(u64, PAGE_SIZE, dir->i_size - off);
		const void *data = dir->i_private + off;
		const struct erofs_dirent *de;
		u32 first, i;

		if (len < PAGE_SIZE && (fmt >> 1) == EROFS_INODE_FLAT_INLINE)
			data = (const u8 *)hdr + ((fmt & 1) ? 64 : 32);
		if (len < sizeof(*de))
			return -EIO;
		de = data;
		first = le16_to_cpu(de->nameoff);
		if (!first || first > len || first % sizeof(*de))
			return -EIO;
		for (i = (pos - off) / sizeof(*de); i < first / sizeof(*de); i++) {
			u32 start = le16_to_cpu(de[i].nameoff);
			u32 end = i + 1 < first / sizeof(*de) ? le16_to_cpu(de[i+1].nameoff) : len;
			u64 id = le64_to_cpu(de[i].nid);
			unsigned int n;

			if (start < first || end < start || end > len)
				return -EIO;
			n = strnlen(data + start, end - start);
			if (!n || n > NAME_MAX)
				return -EIO;
			if (ctx) {
				if (!dir_emit(ctx, data + start, n, id, fs_ftype_to_dtype(de[i].file_type)))
					return 0;
				ctx->pos = off + (i + 1) * sizeof(*de);
			} else if (key->len == n && !memcmp(key->name, data + start, n)) {
				*nid = id;
				return 1;
			}
		}
		pos = off + PAGE_SIZE;
		if (ctx)
			ctx->pos = pos;
	}
	return 0;
}

static int list_dir(struct file *f, struct dir_context *ctx)
{
	return walk(file_inode(f), ctx, NULL, NULL);
}

static struct dentry *lookup(struct inode *dir, struct dentry *d, unsigned int flags)
{
	u64 nid;
	int rc = walk(dir, NULL, &d->d_name, &nid);

	if (rc < 0)
		return ERR_PTR(rc);
	return d_splice_alias(rc ? get_node(dir->i_sb, nid) : NULL, d);
}

static const struct file_operations dir_ops = {
	.iterate_shared = list_dir, .llseek = generic_file_llseek, .read = generic_read_dir,
};
static const struct inode_operations dir_iops = { .lookup = lookup };

static struct inode *get_node(struct super_block *sb, u64 nid)
{
	const struct erofs_inode_compact *h;
	const struct erofs_inode_extended *x;
	struct inode *node;
	u64 at, size, start, tail;
	unsigned int fmt, mode;
	bool ext, packed;

	if (nid >= length / 32)
		return ERR_PTR(-EIO);
	at = meta + nid * 32;
	h = slice(at, sizeof(*h));
	if (!h || h->i_xattr_icount)
		return ERR_PTR(-EOPNOTSUPP);
	fmt = le16_to_cpu(h->i_format);
	mode = le16_to_cpu(h->i_mode);
	ext = fmt & 1;
	packed = (fmt >> 1) == EROFS_INODE_FLAT_INLINE;
	if ((fmt >> 1) != EROFS_INODE_FLAT_PLAIN && !packed)
		return ERR_PTR(-EOPNOTSUPP);
	x = slice(at, sizeof(*x));
	if (ext && !x)
		return ERR_PTR(-EIO);
	size = ext ? le64_to_cpu(x->i_size) : le32_to_cpu(h->i_size);
	start = (u64)le32_to_cpu(h->i_u.raw_blkaddr) << PAGE_SHIFT;
	tail = at + (ext ? 64 : 32);
	if (size > length || (!S_ISDIR(mode) && !S_ISREG(mode) && !S_ISLNK(mode)))
		return ERR_PTR(-EOPNOTSUPP);
	if (S_ISLNK(mode) && size >= PATH_MAX)
		return ERR_PTR(-EIO);
	if (packed) {
		if (S_ISREG(mode) || !slice(tail, size % PAGE_SIZE))
			return ERR_PTR(-EOPNOTSUPP);
		if (size < PAGE_SIZE)
			start = tail;
	}
	if (!size)
		start = 0;
	if (!slice(start, packed && size >= PAGE_SIZE ? size & PAGE_MASK : size))
		return ERR_PTR(-EIO);
	/* No mmap may expose non-file data past the last byte. */
	if (S_ISREG(mode) && memchr_inv(image + start + size, 0, PAGE_ALIGN(size) - size))
		return ERR_PTR(-EIO);
	node = iget_locked(sb, nid);
	if (!node)
		return ERR_PTR(-ENOMEM);
	if (!(node->i_state & I_NEW))
		return node;
	node->i_mode = mode;
	i_uid_write(node, ext ? le32_to_cpu(x->i_uid) : le16_to_cpu(h->i_uid));
	i_gid_write(node, ext ? le32_to_cpu(x->i_gid) : le16_to_cpu(h->i_gid));
	set_nlink(node, ext ? le32_to_cpu(x->i_nlink) : le16_to_cpu(h->i_nlink));
	node->i_size = size;
	node->i_blocks = DIV_ROUND_UP(size, 512);
	node->i_private = (void *)(image + start);
	simple_inode_init_ts(node);
	if (S_ISDIR(mode)) {
		node->i_op = &dir_iops;
		node->i_fop = &dir_ops;
	} else if (S_ISLNK(mode)) {
		node->i_op = &link_ops;
	} else {
		node->i_fop = &file_ops;
	}
	unlock_new_inode(node);
	return node;
}

static const struct super_operations super_ops = { .statfs = simple_statfs };

static int populate(struct super_block *sb, struct fs_context *fc)
{
	const struct erofs_super_block *h;
	struct inode *root;

	length = sods_io->ctl.image_size;
	if (length < PAGE_SIZE || length > VM_IO_GPA - VM_ROOT || !PAGE_ALIGNED(length))
		return -EINVAL;
	if (!image)
		image = memremap(VM_ROOT, length, MEMREMAP_WB);
	if (!image)
		return -ENOMEM;
	h = (void *)(image + EROFS_SUPER_OFFSET);
	if (le32_to_cpu(h->magic) != EROFS_SUPER_MAGIC_V1 || h->blkszbits != PAGE_SHIFT ||
	    h->feature_incompat || h->extra_devices || h->dirblkbits ||
	    le32_to_cpu(h->blocks) != length / PAGE_SIZE)
		return -EINVAL;
	meta = (u64)le32_to_cpu(h->meta_blkaddr) << PAGE_SHIFT;
	sb->s_magic = EROFS_SUPER_MAGIC_V1;
	sb->s_flags |= SB_RDONLY | SB_NOSUID | SB_NODEV;
	sb->s_op = &super_ops;
	sb->s_blocksize = PAGE_SIZE;
	sb->s_blocksize_bits = PAGE_SHIFT;
	sb->s_maxbytes = MAX_LFS_FILESIZE;
	root = get_node(sb, le16_to_cpu(h->root_nid));
	if (IS_ERR(root))
		return PTR_ERR(root);
	if (!S_ISDIR(root->i_mode)) {
		iput(root);
		return -EINVAL;
	}
	sb->s_root = d_make_root(root);
	return sb->s_root ? 0 : -ENOMEM;
}

static int mount_root_ram(struct fs_context *fc)
{
	return get_tree_single(fc, populate);
}

static const struct fs_context_operations context_ops = { .get_tree = mount_root_ram };

static int fs_context(struct fs_context *fc)
{
	fc->ops = &context_ops;
	return 0;
}

static struct file_system_type ram_type = {
	.name = "erofs_ram",
	.init_fs_context = fs_context,
	.kill_sb = kill_anon_super,
};

static int __init register_ram(void)
{
	return register_filesystem(&ram_type);
}
fs_initcall(register_ram);
