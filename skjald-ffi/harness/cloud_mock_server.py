#!/usr/bin/env python3
"""A stand-in Skjald Cloud service for scripts/test-swift-cloud.sh.

Speaks just enough of cloud/docs/contract-v3.md for one run: it accepts an upload, says the job is
done at once and returns a two-line transcript with an outcome. Every request is remembered; GET
/__seen returns them so the harness can check what the client sent (notably X-Skjald-Client).

    cloud_mock_server.py <port-file>     picks a free port, writes it to <port-file>, serves until killed
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SEEN = []
RESULT = {
    "transcript": [
        {"start": 0.0, "end": 1.5, "speaker": "S1", "text": "Vi aftaler lanceringen."},
        {"start": 1.6, "end": 3.0, "speaker": "S2", "text": "Jeg sender oplaegget."},
    ],
    "speakers": [],
    "outcome": {
        "summary": "The team agreed the launch plan.",
        "decisions": [{"t": 1.0, "text": "Launch on Friday", "owner": None}],
        "actions": [{"t": 2.0, "text": "Send the deck", "owner": "Anna"}],
    },
}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):  # quiet
        pass

    def _send(self, status, body=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _note(self, body=b""):
        SEEN.append(
            {
                "method": self.command,
                "path": self.path,
                "client": self.headers.get("X-Skjald-Client"),
                "auth": self.headers.get("Authorization"),
                "bytes": len(body),
                "metadata": b'name="metadata"' in body,
            }
        )

    def do_GET(self):
        if self.path == "/__seen":
            return self._send(200, SEEN)
        self._note()
        if self.path.startswith("/v1/jobs/") and self.path.endswith("/result"):
            return self._send(200, RESULT)
        if self.path.startswith("/v1/jobs/00000000"):
            return self._send(404, {"error": "No such job"})
        if self.path.startswith("/v1/jobs/"):
            return self._send(200, {"status": "done", "transcribedUntil": 3.0})
        if self.path == "/v1/me":
            return self._send(403, {"error": "A key has no account"})
        self._send(404, {"error": "unknown"})

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length) if length else b""
        self._note(body)
        if self.path == "/v1/jobs":
            n = sum(1 for s in SEEN if s["method"] == "POST" and s["path"] == "/v1/jobs")
            return self._send(202, {"jobId": f"job-{n}"})
        self._send(404, {"error": "unknown"})

    def do_DELETE(self):
        self._note()
        self._send(204)


def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    with open(sys.argv[1], "w") as f:
        f.write(str(server.server_address[1]))
    server.serve_forever()


if __name__ == "__main__":
    main()
