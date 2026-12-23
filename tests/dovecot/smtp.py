"""A tiny outgoing mail server with STARTTLS for Tamurt's server tests.

Accepts one user name with the password "secret" and keeps each email as a file.
Usage: smtp.py PORT CERT KEY FOLDER
"""
import base64
import itertools
import socket
import ssl
import sys
import threading
from pathlib import Path

port, cert, key, folder = int(sys.argv[1]), sys.argv[2], sys.argv[3], Path(sys.argv[4])
folder.mkdir(parents=True, exist_ok=True)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
count = itertools.count(1)


def serve(s):
    f = s.makefile("rb")
    say = lambda t: s.sendall(t.encode() + b"\r\n")  # noqa: E731
    say("220 test ready")
    secure = signed_in = False
    while line := f.readline():
        cmd = line.decode("latin-1").strip()
        up = cmd.upper()
        if up.startswith("EHLO"):
            say("250-test")
            say("250 AUTH PLAIN LOGIN" if secure else "250 STARTTLS")
        elif up == "STARTTLS":
            say("220 go")
            s = ctx.wrap_socket(s, server_side=True)
            f, secure = s.makefile("rb"), True
        elif up.startswith("AUTH PLAIN "):
            signed_in = secure and base64.b64decode(cmd[11:]).split(b"\0")[-1] == b"secret"
            say("235 ok" if signed_in else "535 no")
        elif up == "DATA" and signed_in:
            say("354 send")
            body = b""
            while (part := f.readline()) not in (b".\r\n", b""):
                body += part
            (folder / f"{next(count)}.eml").write_bytes(body)
            say("250 kept")
        elif up == "QUIT":
            say("221 bye")
            return
        else:
            say("250 ok" if signed_in or up == "NOOP" else "530 sign in first")


srv = socket.create_server(("127.0.0.1", port))
while True:
    c, _ = srv.accept()

    def run(c=c):
        try:
            serve(c)
        except OSError:
            pass
        finally:
            c.close()
    threading.Thread(target=run, daemon=True).start()
