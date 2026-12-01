"""Stand-in for Polar and the download server. Usage: sales-server.py <dir> <port>"""
import http.server
import json
import os
import sys

root, port = sys.argv[1], int(sys.argv[2])
mode = "ok"
GONE = json.dumps({"error": "ResourceNotFound", "detail": "x"}).encode()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, code, body=b"", kind="application/json"):
        self.send_response(code)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = os.path.join(root, os.path.basename(self.path))
        if not os.path.isfile(path):
            return self.reply(404)
        with open(path, "rb") as file:
            self.reply(200, file.read(), "application/octet-stream")

    def do_PUT(self):
        global mode
        mode = self.path.strip("/")
        self.reply(200)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or "{}")
        with open(os.path.join(root, "calls.log"), "a") as log:
            log.write(f"{self.path} {json.dumps(body)}\n")
        if mode == "wifi":
            return self.reply(404, b"<html>Sign in to Wi-Fi</html>", "text/html")
        if body.get("organization_id") != "test-org":
            return self.reply(404, GONE)
        operation, key = self.path.rsplit("/", 1)[1], body.get("key")
        if operation == "validate":
            return self.reply(404, GONE) if mode == "revoked" else self.reply(200, b'{"status":"granted"}')
        if operation == "deactivate":
            return self.reply(204)
        if key == "FULL":
            return self.reply(403, json.dumps({"error": "NotPermitted", "detail": "limit"}).encode())
        if key not in ("GOOD-1234", "OTHER"):
            return self.reply(404, GONE)
        license_key = {"status": "granted", "benefit_id": "ben" if key == "GOOD-1234" else "x"}
        self.reply(200, json.dumps({"id": "act-1", "license_key": license_key}).encode())


http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
