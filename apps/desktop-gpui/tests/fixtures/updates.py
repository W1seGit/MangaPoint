"""Loopback release fixture. The payload is inert and never executed."""
from contextlib import contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import threading

VERSION = "99.7.3"
ASSET = f"MangaPoint-{VERSION}-linux-x86_64"
CONTENT = b"MangaPoint offline update test\n" * 8192


@contextmanager
def releases():
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            if self.path == "/latest":
                body = json.dumps({
                    "tag_name": f"v{VERSION}",
                    "html_url": root + "/notes",
                    "body": "## What’s new\n- Keep your reading position.\n- Sharper pages on color readers.\n- Remember your favorite sources.",
                    "draft": False,
                    "prerelease": False,
                    "assets": [dict(name=name, browser_download_url=root + "/" + name)
                               for name in (ASSET, "SHA256SUMS.txt")],
                }).encode()
            elif self.path == "/SHA256SUMS.txt":
                body = f"{hashlib.sha256(CONTENT).hexdigest()}  {ASSET}\n".encode()
            elif self.path == "/" + ASSET:
                # First attempt fails integrity verification. Retry succeeds.
                self.server.attempts += 1
                body = b"Invalid fixture" if self.server.attempts % 2 else CONTENT
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        root = f"http://127.0.0.1:{server.server_port}"
        server.attempts = 0
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield root + "/latest"
        finally:
            server.shutdown()
            thread.join()


def configure(profile, env, url):
    # Capture the Linux file manager handoff without opening a real window.
    bin_dir = profile / "test-bin"
    bin_dir.mkdir()
    opener = bin_dir / "xdg-open"
    opener.write_text('#!/bin/sh\nprintf %s "$1" > "$MANGAPOINT_HOME/opened"\n')
    opener.chmod(0o700)
    env.update(PATH=str(bin_dir) + ":" + env["PATH"], MANGAPOINT_UPDATE_URL=url)
