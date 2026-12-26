#!/usr/bin/env python3
"""Resolve flat EROFS layers once, without reading regular file bodies."""
from dataclasses import dataclass, field
import mmap
import os
from pathlib import Path
import stat
import struct
import sys
import tempfile

PAGE = 4096
LIMIT = 1 << 30
MAGIC = 0xE0F5E1E2
DIRECTORY, FILE, LINK = stat.S_IFDIR, stat.S_IFREG, stat.S_IFLNK
TYPE = {DIRECTORY: 2, FILE: 1, LINK: 7}
DIRENT = struct.Struct("<QHBB")


def require(condition, message):
    if not condition:
        raise ValueError(message)


@dataclass(eq=False)
class Node:
    mode: int
    uid: int
    gid: int
    size: int
    mtime: int
    nsec: int
    block: int
    link: bytes = b""
    children: dict = field(default_factory=dict)
    links: int = 0
    nid: int = 0
    inline: bool = False

    @property
    def kind(self):
        return stat.S_IFMT(self.mode)


def read_layer(data, base):
    def num(offset, width=4):
        require(0 <= offset <= len(data) - width, "truncated EROFS field")
        return int.from_bytes(data[offset:offset+width], "little")

    sb = 1024
    require(num(sb) == MAGIC and num(sb+12, 1) == 12 and not num(sb+13, 1)
            and num(sb+36) * PAGE == len(data) and not num(sb+80)
            and not num(sb+86, 2) and not num(sb+90, 1), "unsupported EROFS superblock")
    meta = num(sb+40) * PAGE
    nodes = {}

    def inode(nid, depth):
        require(depth < 256, "excessive directory depth")
        if nid in nodes:
            require(nodes[nid].kind != DIRECTORY, "directory alias or cycle")
            return nodes[nid]
        pos = meta + nid * 32
        fmt = num(pos, 2)
        mode = num(pos+4, 2)
        ext, inline = fmt & 1, fmt >> 1 == 2
        require(fmt >> 1 in (0, 2) and not num(pos+2, 2), "non-flat inode or xattrs")
        size = num(pos+8, 8 if ext else 4)
        block = num(pos+16)
        start = block * PAGE
        tail = pos + (64 if ext else 32)
        full, rest = divmod(size, PAGE)
        require(tail <= len(data) and (not full or start + full * PAGE <= len(data)),
                "invalid extent")
        last = tail if inline else start + full * PAGE
        require(not rest or last + rest <= len(data), "invalid tail")
        kind = stat.S_IFMT(mode)
        require(kind in TYPE or (kind == stat.S_IFCHR and block == 0), "unsupported file type")
        require(not inline or kind in (DIRECTORY, LINK), "pack files with -E noinline_data")
        node = nodes[nid] = Node(mode, num(pos+24, 4 if ext else 2),
                                num(pos+28, 4) if ext else num(pos+26, 2), size,
                                num(pos+32, 8) if ext else num(sb+24, 8),
                                num(pos+40) if ext else num(sb+32), base + block if size else 0)
        if kind == LINK:
            require(0 < size < PAGE, "unsupported symlink")
            node.link = data[last:last+size]
            require(b"\0" not in node.link, "invalid symlink")
        if kind != DIRECTORY:
            return node
        for index in range(full + bool(rest)):
            off, n = (start + index*PAGE, PAGE) if index < full else (last, rest)
            require(n >= DIRENT.size, "truncated directory")
            first = num(off+8, 2)
            require(0 < first <= n and first % DIRENT.size == 0, "bad dirent table")
            for i in range(0, first, DIRENT.size):
                child, begin, _, _ = DIRENT.unpack_from(data, off+i)
                end = num(off+i+DIRENT.size+8, 2) if i+DIRENT.size < first else n
                require(first <= begin < end <= n, "bad directory offset")
                name = data[off+begin:off+end].rstrip(b"\0")
                require(0 < len(name) <= 255 and b"/" not in name and b"\0" not in name
                        and name not in node.children, "invalid name")
                if name not in (b".", b".."):
                    node.children[name] = inode(child, depth+1)
        return node

    root = inode(num(sb+14, 2), 0)
    require(root.kind == DIRECTORY, "root must be a directory")
    return root


def overlay(lower, upper):
    # OCI whiteouts hide only lower entries, independent of archive order.
    items = upper.children
    dst = lower.children if lower and lower.kind == DIRECTORY else {}
    if b".wh..wh..opq" in items:
        dst.clear()
    for name, node in items.items():
        if name.startswith(b".wh."):
            dst.pop(name[4:], None)
        elif node.kind == stat.S_IFCHR:
            dst.pop(name, None)
    for name, node in items.items():
        if name.startswith(b".wh.") or node.kind == stat.S_IFCHR:
            continue
        if node.kind == DIRECTORY:
            overlay(dst.get(name), node)
        dst[name] = node
    upper.children = dst
    return upper


def directory(node, parent):
    names = {**node.children, b".": node, b"..": parent}
    group, size = [], 0
    result = bytearray()

    def emit():
        pos = len(group) * DIRENT.size
        for name, child in group:
            result.extend(DIRENT.pack(child.nid, pos, TYPE[child.kind], 0))
            pos += len(name)
        result.extend(b"".join(name for name, _ in group))

    for name, child in sorted(names.items()):
        need = DIRENT.size + len(name)
        if size + need > PAGE:
            emit()
            result.extend(bytes(PAGE-size))
            group, size = [], 0
        group.append((name, child))
        size += need
    emit()
    return result


def metadata(root, layers_size):
    nodes = {}

    def visit(node, parent):
        if node in nodes:
            node.links += 1
            return
        nodes[node] = parent
        node.links = 1
        if node.kind == DIRECTORY:
            node.links = 2 + sum(x.kind == DIRECTORY for x in node.children.values())
            for _, child in sorted(node.children.items()):
                visit(child, node)

    visit(root, root)
    # Count names once to place the inode slots. Re-encode directories
    # with the final NIDs. Inline only metadata that fits in a single page.
    pos = 64
    for node, parent in nodes.items():
        if node.kind == DIRECTORY:
            node.size = len(directory(node, parent))
        node.inline = node.kind != FILE and node.size <= PAGE - 64
        n = 64 + (node.size if node.inline else 0)
        if pos % PAGE + n > PAGE:
            pos += -pos % PAGE
        node.nid = pos // 32
        pos += n + (-n % 32)
    buf = bytearray(PAGE + pos + (-pos % PAGE))
    for node, parent in nodes.items():
        if node.kind == FILE:
            continue
        payload = directory(node, parent) if node.kind == DIRECTORY else node.link
        if node.inline:
            node.block = 0
            start = PAGE + node.nid * 32 + 64
            buf[start:start+len(payload)] = payload
        else:
            node.block = len(buf) // PAGE
            buf.extend(payload)
            buf.extend(bytes(-len(payload) % PAGE))
    total = len(buf) + layers_size
    require(total <= LIMIT, "combined image exceeds GPA reservation")
    for i, node in enumerate(nodes, 1):
        block = node.block + (len(buf)//PAGE if node.kind == FILE and node.size else 0)
        struct.pack_into("<HHHHQIIIIQII", buf, PAGE + node.nid*32, 5 if node.inline else 1, 0, node.mode, 0,
                         node.size, block, i, node.uid, node.gid, node.mtime, node.nsec, node.links)
    struct.pack_into("<IIIBBHQQIII", buf, 1024, MAGIC, 0, 2, 12, 0, root.nid, len(nodes),
                     0, 0, total//PAGE, 1)
    return buf


def merge(target, layers):
    require(0 < len(layers) <= 128, "expected 1 to 128 ordered layers")
    root, size = None, 0
    paths = [Path(p).resolve(strict=True) for p in layers]
    for path in paths:
        with path.open("rb") as f:
            n = os.fstat(f.fileno()).st_size
            require(PAGE <= n <= LIMIT - size and n % PAGE == 0, "bad layer length")
            with mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
                root = overlay(root, read_layer(data, size//PAGE))
            size += n
    header = metadata(root, size)
    target = Path(target)
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        staging = Path(temp)/"manifest"
        staging.mkdir()
        (staging/"0000").write_bytes(header)
        for i, path in enumerate(paths, 1):
            (staging/f"{i:04}").symlink_to(os.path.relpath(path, target))
        staging.rename(target)
    return len(header), size


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("usage: merge.py NEW_MANIFEST BASE.erofs [UPPER.erofs ...]")
    print("metadata bytes %d, referenced bytes %d" % merge(sys.argv[1], sys.argv[2:]))
