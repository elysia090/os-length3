"""Exercise the bundled loopback server, independently of the browser smoke."""
from http.client import HTTPConnection
from pathlib import Path
import os
import runpy
from tempfile import TemporaryDirectory
from threading import Thread
import unittest

here = Path(__file__).parent
launch = runpy.run_path(here / "local-web-launch.py")


class LocalWhy(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        site = Path(temporary.name) / "site"
        site.mkdir()
        (site / "_headers").write_bytes((here.parent / "app/public/_headers").read_bytes())
        (site / "index.html").write_bytes(b"The Why app")
        (site / "code.wasm").write_bytes(b"0123456789")
        outside = site.parent / "outside"
        outside.write_bytes(b"not part of site")
        (site / "alias.txt").symlink_to(outside)
        (site / "alias").symlink_to(site.parent, target_is_directory=True)
        root = os.open(site, launch["DIRECTORY"])
        self.addCleanup(os.close, root)
        self.server = launch["ThreadingHTTPServer"]((launch["HOST"], 0), launch["StaticWhy"])
        self.server.root = root
        self.server.authority = f"{launch['HOST']}:{self.server.server_port}"
        self.server.policy = launch["isolation_headers"](root)
        listener = Thread(target=self.server.serve_forever, daemon=True)
        listener.start()
        self.addCleanup(listener.join)
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def ask(self, path="/", method="GET", **headers):
        request = HTTPConnection(launch["HOST"], self.server.server_port, timeout=3)
        try:
            request.request(method, path, headers=headers)
            result = request.getresponse()
            return result.status, result.headers, result.read()
        finally:
            request.close()

    def test_index_has_the_browser_policy(self):
        code, headers, body = self.ask("/?open=why")
        self.assertEqual((code, body), (200, b"The Why app"))
        self.assertEqual(headers["Cross-Origin-Opener-Policy"], "same-origin")
        self.assertEqual(headers["Cross-Origin-Embedder-Policy"], "require-corp")
        self.assertIn("worker-src 'self'", headers["Content-Security-Policy"])

    def test_ranges_and_head_have_the_right_length(self):
        code, headers, body = self.ask("/code.wasm", Range="bytes=2-4")
        self.assertEqual((code, body), (206, b"234"))
        self.assertEqual(headers["Content-Type"], "application/wasm")
        self.assertEqual(headers["Content-Range"], "bytes 2-4/10")
        self.assertEqual(self.ask("/code.wasm", Range="bytes=-2")[2], b"89")
        self.assertEqual(self.ask("/code.wasm", Range="bytes=9-")[2], b"9")
        code, headers, body = self.ask("/code.wasm", method="HEAD")
        self.assertEqual((code, headers["Content-Length"], body), (200, "10", b""))
        code, headers, body = self.ask("/code.wasm", Range="bytes=10-10")
        self.assertEqual((code, headers["Content-Range"], body), (416, "bytes */10", b""))

    def test_serves_only_plain_files_under_site_and_its_own_host(self):
        self.assertEqual(self.ask(Host="different.invalid")[0], 400)
        for path in ("/_headers", "/v1/about", "/alias.txt", "/alias/outside",
                     "/../outside", "/%2e%2e/outside", "/not-present"):
            self.assertEqual(self.ask(path)[0], 404, path)


if __name__ == "__main__":
    unittest.main()
