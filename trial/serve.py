#!/usr/bin/env python3
"""Serves a folder as GitHub does, also in parts; `serve.py <folder> <log>` notes every answer's bytes."""
import http.server, os, re, sys

class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        path = self.translate_path(self.path)
        if not os.path.isfile(path):
            self.note(404, 0); return self.send_error(404)
        size, asked = os.path.getsize(path), re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
        first, last = (int(asked[1]), min(int(asked[2]), size - 1)) if asked else (0, size - 1)
        self.send_response(206 if asked else 200)
        if asked: self.send_header("Content-Range", f"bytes {first}-{last}/{size}")
        self.send_header("Content-Length", str(last - first + 1)); self.end_headers()
        sent = 0
        with open(path, "rb") as f:
            f.seek(first)
            try:
                while sent < last - first + 1:
                    part = f.read(min(1 << 20, last - first + 1 - sent)); self.wfile.write(part); sent += len(part)
            except OSError: pass
        self.note(206 if asked else 200, sent)
    def note(self, code, sent):
        with open(sys.argv[2], "a") as log: print(self.path, code, self.headers.get("Range", "whole"), sent, file=log)
    def log_message(self, *_): pass

os.chdir(sys.argv[1])
http.server.ThreadingHTTPServer(("127.0.0.1", 8000), Handler).serve_forever()
