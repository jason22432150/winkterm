"""CI-only restricted HTTPS registry tunnel for disposable build containers."""
import select
import socket
import socketserver
import sys

ALLOWED = {s.encode("ascii") + b":443" for s in sys.argv[1:]}


class Tunnel(socketserver.StreamRequestHandler):
    # Unbuffered parsing: do not read past request headers into TLS data.
    rbufsize = 0

    def handle(self):
        self.connection.settimeout(15)
        parts = self.rfile.readline(2049).strip().split()
        if (len(parts) != 3 or parts[0] != b"CONNECT" or parts[1] not in ALLOWED
                or parts[2] not in (b"HTTP/1.0", b"HTTP/1.1")):
            self.wfile.write(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")
            return
        for _ in range(40):
            line = self.rfile.readline(2049)
            if line == b"\r\n":
                break
            if not line or len(line) > 2048:
                return
        else:
            return
        host = parts[1][:-4].decode("ascii")
        with socket.create_connection((host, 443), timeout=30) as upstream:
            self.wfile.write(b"HTTP/1.1 200 Connection established\r\n\r\n")
            while True:
                ready, _, _ = select.select([self.connection, upstream], [], [], 120)
                if not ready:
                    return
                for src in ready:
                    data = src.recv(65536)
                    if not data:
                        return
                    (upstream if src is self.connection else self.connection).sendall(data)


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True


if __name__ == "__main__":
    with Server(("0.0.0.0", 3128), Tunnel) as server:
        server.serve_forever()
