"""Disposable loopback RFB 3.8 fixture for real noVNC rendering/input.
No desktop, authentication secret, external listener or arbitrary commands.
"""
import json
import socket
import struct
import sys
from pathlib import Path

root = Path(sys.argv[1])
WIDTH, HEIGHT = 64, 48
# Fixed color in negotiated true-color format, no external display.
COLOR = (32, 96, 192)


def exact(sock, n):
    buf = bytearray()
    while len(buf) < n:
        part = sock.recv(n - len(buf))
        if not part:
            raise EOFError()
        buf.extend(part)
    return bytes(buf)


def record(kind, **fields):
    with (root / "rfb-events.jsonl").open("a", encoding="utf-8") as out:
        out.write(json.dumps(dict(kind=kind, **fields)) + "\n")


def serve(sock, index):
    sock.settimeout(45)
    sock.sendall(b"RFB 003.008\n")
    assert exact(sock, 12) == b"RFB 003.008\n"
    # First connection deliberately requires VNC authentication. The viewer
    # must display a credential prompt and close, not invent a password.
    if index == 1:
        sock.sendall(b"\x01\x02")
        assert exact(sock, 1) == b"\x02"
        sock.sendall(bytes(16))
        # The browser may cancel before sending a challenge response.
        try:
            exact(sock, 16)
        except EOFError:
            record("auth_cancelled", connection=index)
            return
        reason = b"Fixture authentication rejected"
        sock.sendall(struct.pack("!II", 1, len(reason)) + reason)
        record("auth_rejected", connection=index)
        return
    sock.sendall(b"\x01\x01")
    assert exact(sock, 1) == b"\x01"
    sock.sendall(bytes(4))
    exact(sock, 1)  # ClientInit shared flag
    fmt = struct.pack("!BBBBHHHBBBxxx", 32, 24, 0, 1, 255, 255, 255, 16, 8, 0)
    name = b"WinkTerm RFB fixture"
    sock.sendall(struct.pack("!HH", WIDTH, HEIGHT) + fmt + struct.pack("!I", len(name)) + name)
    record("ready", connection=index)
    drawn = False
    while True:
        msg = exact(sock, 1)[0]
        if msg == 0:
            exact(sock, 3)
            fmt = exact(sock, 16)
        elif msg == 2:
            _, count = struct.unpack("!BH", exact(sock, 3))
            assert count <= 256
            exact(sock, count * 4)
        elif msg == 3:
            exact(sock, 9)
            if drawn:
                continue
            bpp, depth, endian, true, rmax, gmax, bmax, rs, gs, bs = struct.unpack("!BBBBHHHBBBxxx", fmt)
            assert bpp in (8, 16, 32) and true == 1
            pixel = sum((c * maximum // 255) << shift for c, maximum, shift in zip(COLOR, (rmax, gmax, bmax), (rs, gs, bs)))
            raw = pixel.to_bytes(bpp // 8, "big" if endian else "little")
            sock.sendall(struct.pack("!BBHHHHHi", 0, 0, 1, 0, 0, WIDTH, HEIGHT, 0) + raw * WIDTH * HEIGHT)
            drawn = True
            record("drawn", connection=index)
        elif msg == 4:
            down, _, key = struct.unpack("!BHI", exact(sock, 7))
            record("key", connection=index, down=down, key=key)
        elif msg == 5:
            mask, x, y = struct.unpack("!BHH", exact(sock, 5))
            record("pointer", connection=index, mask=mask, x=x, y=y)
        elif msg == 6:
            size = struct.unpack("!xxxI", exact(sock, 7))[0]
            assert size <= 65536
            exact(sock, size)
        elif msg == 150:
            exact(sock, 9)  # EnableContinuousUpdates
        elif msg == 248:
            flags, size = struct.unpack("!xxxIB", exact(sock, 8))
            assert size <= 64
            payload = exact(sock, size)
            if flags & 0x80000000:
                sock.sendall(struct.pack("!BxxxIB", 248, flags & 3, size) + payload)
        else:
            raise AssertionError("Unexpected RFB client message type: " + str(msg))


with socket.socket() as listener:
    for port in range(5900, 6000):
        try:
            listener.bind(("127.0.0.1", port))
            break
        except OSError:
            continue
    else:
        raise RuntimeError("No fixture port")
    listener.listen(2)
    listener.settimeout(180)
    (root / "rfb.port").write_text(str(port), encoding="ascii")
    for index in range(1, 9):
        peer, _ = listener.accept()
        with peer:
            record("accepted", connection=index)
            try:
                serve(peer, index)
            except (EOFError, ConnectionResetError, BrokenPipeError):
                pass
            finally:
                record("closed", connection=index)
