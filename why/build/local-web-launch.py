#!/usr/bin/env python3
"""Open the unpacked Why web app on an isolated, stable loopback origin."""
from argparse import ArgumentParser
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import mimetypes
import os
import re
import stat
import subprocess
import sys

HOST = "127.0.0.1"
PORT = 7479
DIRECTORY = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
FILE = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
MIME = {".js": "text/javascript", ".wasm": "application/wasm"}


@contextmanager
def asset(root, name):
    """Keep traversal under the opened site directory; never follow symlinks."""
    directory = os.dup(root)
    try:
        *parents, leaf = name.split("/")
        for component in parents:
            child = os.open(component, DIRECTORY, dir_fd=directory)
            os.close(directory)
            directory = child
        fd = os.open(leaf, FILE, dir_fd=directory)
        with os.fdopen(fd, "rb") as body:
            info = os.fstat(body.fileno())
            if not stat.S_ISREG(info.st_mode):
                raise FileNotFoundError(name)
            yield body, info.st_size
    finally:
        os.close(directory)


def path_for(target):
    path = target.partition("?")[0]
    if path == "/":
        return "index.html"
    if not re.fullmatch(r"/[A-Za-z0-9_.\-/]+", path):
        return None
    parts = path[1:].split("/")
    if any(not part or part.startswith(".") for part in parts) or parts == ["_headers"]:
        return None
    return "/".join(parts)


def byte_range(header, size):
    request = re.fullmatch(r"bytes=([0-9]{0,20})-([0-9]{0,20})", header)
    if not request or not size:
        return None
    a, b = request.groups()
    if not a:
        return (max(0, size - int(b)), size - 1) if b and int(b) else None
    start, end = int(a), min(int(b), size - 1) if b else size - 1
    return (start, end) if start <= end else None


def isolation_headers(root):
    """Use exactly the ordinary build's all-path policy, not test headers."""
    with asset(root, "_headers") as (source, size):
        if size > 16_384:
            raise ValueError("invalid Why isolation policy")
        rules = source.read().decode("ascii").splitlines()
    glob = rules.index("/*")
    headers = {}
    for line in rules[glob + 1:]:
        if not line.startswith("  "):
            break
        key, separator, value = line.strip().partition(": ")
        if not separator or not re.fullmatch(r"[A-Za-z0-9-]+", key) or not value or key in headers:
            raise ValueError("invalid Why isolation header")
        headers[key] = value
    if (not headers.get("Content-Security-Policy") or
            headers.get("Cross-Origin-Opener-Policy") != "same-origin" or
            headers.get("Cross-Origin-Embedder-Policy") != "require-corp"):
        raise ValueError("Why requires its exact build-time isolation headers")
    return headers


class StaticWhy(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 30

    def do_HEAD(self):
        self.serve(head=True)

    def do_GET(self):
        self.serve(head=False)

    def headers_for(self, code, length, extra):
        self.send_response(code)
        for key, value in self.server.policy.items():
            self.send_header(key, value)
        self.send_header("Content-Length", str(length))
        self.send_header("Cache-Control", "no-store")
        for key, value in extra.items():
            self.send_header(key, value)
        self.end_headers()

    def serve(self, head):
        if self.headers.get_all("Host") != [self.server.authority]:
            self.headers_for(400, 0, {})
            self.close_connection = True
            return
        name = path_for(self.path)
        if name is None:
            self.headers_for(404, 0, {})
            return
        with ExitStack() as opened:
            try:
                body, size = opened.enter_context(asset(self.server.root, name))
            except OSError:
                self.headers_for(404, 0, {})
                return
            try:
                self.transfer(name, body, size, head)
            except OSError:
                self.close_connection = True

    def transfer(self, name, body, size, head):
        ranges = [] if head else (self.headers.get_all("Range") or [])
        span = byte_range(ranges[0], size) if len(ranges) == 1 else None
        if ranges and span is None:
            self.headers_for(416, 0, {"Content-Range": f"bytes */{size}"})
            return
        kind = MIME.get(Path(name).suffix) or mimetypes.guess_type(name)[0] or "application/octet-stream"
        extra = {"Content-Type": kind, "Accept-Ranges": "bytes"}
        start, end = span if span is not None else (0, size - 1)
        if span is not None:
            extra["Content-Range"] = f"bytes {start}-{end}/{size}"
        remaining = end - start + 1
        self.headers_for(206 if span is not None else 200, remaining, extra)
        if not head:
            body.seek(start)
            while remaining:
                data = body.read(min(remaining, 128 * 1024))
                if not data:
                    self.close_connection = True
                    break
                self.wfile.write(data)
                remaining -= len(data)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--port", metavar="PORT", type=int, default=PORT,
                        help="use a different browser storage origin (default: %(default)s)")
    parser.add_argument("--no-open", action="store_true", help="serve without opening the desktop browser")
    opts = parser.parse_args()
    if not 1 <= opts.port <= 65535:
        parser.error("--port must be a fixed port from 1 to 65535")
    try:
        root = os.open(Path(__file__).resolve().parent / "site", DIRECTORY)
        try:
            policy = isolation_headers(root)
            with asset(root, "index.html"):
                pass
            with ThreadingHTTPServer((HOST, opts.port), StaticWhy) as server:
                server.root = root
                server.authority = f"{HOST}:{opts.port}"
                server.policy = policy
                origin = f"http://{server.authority}/"
                if not opts.no_open:
                    subprocess.Popen(["xdg-open", origin], stdin=subprocess.DEVNULL)
                print(f"Why: {origin}", flush=True)
                server.serve_forever()
        finally:
            os.close(root)
    except KeyboardInterrupt:
        pass
    except (OSError, ValueError) as err:
        print(f"Cannot start local Why: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
