#!/usr/bin/env python3
import json, socket, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
from e2e import HELPERS
port = int(Path("/tmp/e2e-port").read_text().split()[0])
s = socket.create_connection(("127.0.0.1", port)); f = s.makefile("rw")
f.write(json.dumps({"js": HELPERS + sys.argv[1], "timeoutMs": 60000}) + "\n"); f.flush()
r = json.loads(f.readline()); print(r["value"] if r["ok"] else "ERROR: " + r["value"])
