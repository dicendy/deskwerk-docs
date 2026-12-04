"""Serve the stand's server folder over HTTPS on 127.0.0.1 (README.md). No directory listings;
catalogs are never cached, MSIs are cached like on the real server."""
import argparse
import functools
import http.server
import ssl

parser = argparse.ArgumentParser()
parser.add_argument("--root", required=True)
parser.add_argument("--cert", required=True, help="PEM: the server certificate, then its CA")
parser.add_argument("--key", required=True)
parser.add_argument("--port", type=int, default=5443)
args = parser.parse_args()


class Handler(http.server.SimpleHTTPRequestHandler):
    def list_directory(self, path):
        self.send_error(403, "Directory listing is disabled")
        return None

    def send_response(self, code, message=None):
        super().send_response(code, message)
        path = getattr(self, "path", "").split("?", 1)[0].split("#", 1)[0]
        if path.endswith("/catalog.json"):
            self.send_header("Cache-Control", "no-cache, max-age=0")
        elif path.endswith(".msi"):
            self.send_header("Cache-Control", "public, max-age=31536000, immutable" if code in (200, 304) else "no-store")


server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), functools.partial(Handler, directory=args.root))
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(args.cert, args.key)
server.socket = context.wrap_socket(server.socket, server_side=True)
print(f"Serving {args.root} at https://localhost:{args.port}/", flush=True)
server.serve_forever()
