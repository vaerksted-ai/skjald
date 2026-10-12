#!/usr/bin/env python3
"""A model host for tests/BackgroundModelDownload: what Hugging Face's CDN, GitHub releases and the Parakeet host do
(probed read-only, see docs/MODEL_DOWNLOAD_TEST_PLAN.md) plus the ways a host can misbehave.

  usage: rangeserver.py <port> <dir>      the dir holds big.bin (any bytes); every path below serves it

  /big.bin       fast; Accept-Ranges, 206 + Content-Range, strong ETag, If-Range honoured (a stale validator gets 200)
  /slow.bin      the same, throttled so a transfer can be stopped half way
  /changing.bin  throttled; GET /ctl/flip swaps its contents (new ETag, same length) mid-life
  /norange.bin   throttled; ignores Range (always 200, no Accept-Ranges)
  /expired.bin   throttled; a Range request is answered 403 (a signed CDN address that has expired)
  /gone.bin      throttled; a Range request is answered 416 (the server cannot satisfy it)
  /drop.bin      the first full request is cut after 8 MB (Content-Length promised, connection closed);
                 requests with a Range are served in full
  /ctl/log       JSON: one entry per request {path, range, ifRange, status}
  /ctl/sha/<p>   sha256 of what <p> serves now
  /ctl/reset     forget the log, un-flip, re-arm drop.bin
"""
import hashlib
import json
import os
import re
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1])
ROOT = sys.argv[2]
STATE = {"flipped": False, "dropped": False, "log": []}
LOCK = threading.Lock()
THROTTLED = {"/slow.bin", "/changing.bin", "/norange.bin", "/expired.bin", "/gone.bin"}
FLIP = bytes(b ^ 0x5A for b in range(256))
CHUNK = 256 * 1024
PAUSE = 0.02          # 256 KB per 20 ms: about 12 MB/s, a 30 MB file takes 2.5 s


def body_for(path):
    with open(os.path.join(ROOT, "big.bin"), "rb") as f:
        data = f.read()
    if path == "/changing.bin" and STATE["flipped"]:
        # Same length, different bytes: only the validator tells the two apart.
        return data.translate(FLIP)
    return data


def etag_for(path, data):
    return '"%s"' % hashlib.sha256(data).hexdigest()[:32]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def _record(self, status):
        with LOCK:
            STATE["log"].append({"path": self.path, "range": self.headers.get("Range"),
                                 "ifRange": self.headers.get("If-Range"), "status": status})

    def _json(self, obj):
        raw = json.dumps(obj).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_HEAD(self):
        self._serve(head=True)

    def do_GET(self):
        if self.path == "/ctl/log":
            return self._json(STATE["log"])
        if self.path == "/ctl/flip":
            with LOCK:
                STATE["flipped"] = True
            return self._json({"flipped": True})
        if self.path == "/ctl/reset":
            with LOCK:
                STATE.update({"flipped": False, "dropped": False, "log": []})
            return self._json({"reset": True})
        m = re.match(r"^/ctl/sha(/.+)$", self.path)
        if m:
            return self._json({"sha256": hashlib.sha256(body_for(m.group(1))).hexdigest()})
        self._serve(head=False)

    def _serve(self, head):
        path = self.path.split("?")[0]
        if path not in {"/big.bin", "/slow.bin", "/changing.bin", "/norange.bin", "/expired.bin", "/gone.bin", "/drop.bin"}:
            self._record(404)
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        data = body_for(path)
        total = len(data)
        etag = etag_for(path, data)
        rng = self.headers.get("Range")
        if_range = self.headers.get("If-Range")
        honours_range = path != "/norange.bin"
        start, end, status = 0, total - 1, 200
        if rng and honours_range:
            if path == "/expired.bin":
                self._record(403)
                self.send_response(403)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            if path == "/gone.bin":
                self._record(416)
                self.send_response(416)
                self.send_header("Content-Range", "bytes */%d" % total)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            m = re.match(r"^bytes=(\d*)-(\d*)$", rng)
            # RFC 9110: a stale If-Range validator means "send the whole thing", as a 200.
            fresh = if_range is None or if_range == etag
            if m and fresh:
                s, e = m.groups()
                if s == "":
                    start = max(0, total - int(e))
                else:
                    start = int(s)
                    end = min(total - 1, int(e)) if e else total - 1
                if start >= total:
                    self._record(416)
                    self.send_response(416)
                    self.send_header("Content-Range", "bytes */%d" % total)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                status = 206
        self._record(status)
        length = end - start + 1
        self.send_response(status)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(length))
        self.send_header("ETag", etag)
        self.send_header("Last-Modified", "Thu, 04 Dec 2025 07:57:04 GMT")
        if honours_range:
            self.send_header("Accept-Ranges", "bytes")
        if status == 206:
            self.send_header("Content-Range", "bytes %d-%d/%d" % (start, end, total))
        self.end_headers()
        if head:
            return
        cut = None
        if path == "/drop.bin" and not rng:
            with LOCK:
                if not STATE["dropped"]:
                    STATE["dropped"] = True
                    cut = 8 * 1024 * 1024
        sent = 0
        try:
            while sent < length:
                n = min(CHUNK, length - sent)
                if cut is not None and sent + n > cut:
                    n = cut - sent
                self.wfile.write(data[start + sent:start + sent + n])
                sent += n
                if cut is not None and sent >= cut:
                    self.wfile.flush()
                    self.close_connection = True
                    self.connection.shutdown(2)
                    return
                if path in THROTTLED:
                    time.sleep(PAUSE)
        except (BrokenPipeError, ConnectionResetError):
            pass


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
