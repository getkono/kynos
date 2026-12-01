"""Diagnostic for #1530, never merged: answer 618 to the first GET of each path."""

import os
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

seen, lock = {}, threading.Lock()


class Fault(BaseHTTPRequestHandler):
    def do_HEAD(self):
        self.answer(200, b"", "application/octet-stream")

    def do_GET(self):
        with lock:
            seen[self.path] = seen.get(self.path, 0) + 1
            first = seen[self.path] == 1
        print(f"fault GET {self.path} number {seen[self.path]}", flush=True)
        if first or os.environ.get("FAULT") == "persistent":
            return self.answer(618, b"<html>Error 618 jwt:expired</html>", "text/html")
        with urllib.request.urlopen("https://github.com" + self.path, timeout=60) as reply:
            self.answer(200, reply.read(), "application/octet-stream")

    def answer(self, status, body, kind):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command == "GET":
            self.wfile.write(body)

    def log_message(self, *_):
        pass


ThreadingHTTPServer(("127.0.0.1", 18618), Fault).serve_forever()
