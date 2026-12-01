"""Tests that the download relay passes on a whole reply and nothing else."""

import http.client
import os
import subprocess
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

RELAY = Path(__file__).with_name("relay.py")
ARCHIVE = bytes(range(256)) * 4096


class Upstream(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/redirected":
            self.reply(302, b"", location="/whole")
        elif self.path == "/expired-redirect":
            self.reply(302, b"", location="/618")
        elif self.path == "/short":
            self.reply(200, ARCHIVE[:1000], length=len(ARCHIVE))
        elif self.path == "/whole":
            self.reply(200, ARCHIVE)
        else:
            self.reply(int(self.path[1:]), b"<html>a page, not an archive</html>")

    def reply(self, status, body, location=None, length=None):
        self.send_response(status)
        if location:
            self.send_header("Location", location)
        self.send_header("Content-Length", str(len(body) if length is None else length))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class RelayTest(unittest.TestCase):
    def setUp(self):
        self.upstream = ThreadingHTTPServer(("127.0.0.1", 0), Upstream)
        threading.Thread(target=self.upstream.serve_forever, daemon=True).start()
        self.addCleanup(self.upstream.server_close)
        self.addCleanup(self.upstream.shutdown)
        origin = f"http://127.0.0.1:{self.upstream.server_address[1]}"
        self.relay = subprocess.Popen(
            [sys.executable, "-I", str(RELAY)],
            env={**os.environ, "RELAY_UPSTREAM": origin},
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        self.addCleanup(self.relay.stdout.close)
        self.addCleanup(self.relay.wait)
        self.addCleanup(self.relay.kill)
        self.port = int(self.relay.stdout.readline())

    def fetch(self, path, method="GET"):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        self.addCleanup(connection.close)
        connection.request(method, path)
        reply = connection.getresponse()
        return reply.status, reply.read()

    def test_a_whole_body_passes_through_a_redirect(self):
        self.assertEqual(self.fetch("/whole"), (200, ARCHIVE))
        self.assertEqual(self.fetch("/redirected"), (200, ARCHIVE))

    def test_a_status_outside_the_standard_classes_is_a_bad_gateway(self):
        for path in ("/618", "/expired-redirect"):
            with self.subTest(path):
                self.assertEqual(self.fetch(path), (502, b""))

    def test_a_body_shorter_than_its_length_is_a_bad_gateway(self):
        self.assertEqual(self.fetch("/short"), (502, b""))

    def test_a_success_other_than_200_is_a_bad_gateway(self):
        self.assertEqual(self.fetch("/203"), (502, b""))

    def test_a_server_error_is_a_bad_gateway_and_a_client_error_is_kept(self):
        self.assertEqual(self.fetch("/503"), (502, b""))
        self.assertEqual(self.fetch("/404"), (404, b""))

    def test_a_probe_is_answered_without_a_body(self):
        self.assertEqual(self.fetch("/618", method="HEAD"), (200, b""))


if __name__ == "__main__":
    unittest.main()
