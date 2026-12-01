"""Relay release downloads, answering 502 for any upstream reply that is not whole.

GitHub's asset CDN sometimes answers a release download with status 618
(`jwt:expired`) and a short HTML page. mise counts only 4xx and 5xx as errors,
so it would save that page as the archive, fail its checksum and retry nothing.
Here every status but 200, and a body shorter than its `Content-Length`, becomes
a 502, which mise retries up to `MISE_HTTP_RETRIES`, each time following a
fresh redirect. Nothing here verifies an archive: mise still checks it against
`mise.lock`.

Prints the port it listens on, on 127.0.0.1, as its first line of output.
"""

import http.client
import os
import sys
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# The only host a request is forwarded to; a redirect from it is followed.
UPSTREAM = os.environ.get("RELAY_UPSTREAM", "https://github.com")
TIMEOUT = 60


class Relay(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    # mise probes a download before fetching it; the fetch decides.
    def do_HEAD(self):
        self.answer(200, None)

    def do_GET(self):
        request = urllib.request.Request(
            UPSTREAM + self.path,
            headers={"User-Agent": "kynos-setup", "Accept-Encoding": "identity"},
        )
        try:
            with urllib.request.urlopen(request, timeout=TIMEOUT) as reply:
                # Raises `IncompleteRead` on a body shorter than its length.
                body = reply.read()
                status = reply.status
        except urllib.error.HTTPError as error:
            status, body = error.code, b""
        except (OSError, http.client.HTTPException) as error:
            print(f"GET {self.path}: {error!r}", file=sys.stderr, flush=True)
            return self.answer(502, b"")
        if status == 200 and body:
            return self.answer(200, body)
        print(f"GET {self.path}: upstream answered {status}", file=sys.stderr, flush=True)
        # A 4xx is the caller's to see and not to retry; nothing else is usable.
        return self.answer(status if 400 <= status < 500 else 502, b"")

    def answer(self, status, body):
        self.send_response(status)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(body or b"")))
        self.end_headers()
        if body:
            self.wfile.write(body)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Relay)
    print(server.server_address[1], flush=True)
    server.serve_forever()
