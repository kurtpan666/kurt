#!/usr/bin/env python3
"""Recovers the pictures smoke.sh printed into a CI log: shots-from-log.py LOG OUTDIR"""
import base64, os, re, sys

log, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
name, buf = None, []
for line in open(log, encoding="utf-8", errors="replace"):
    line = re.sub(r"^\S+Z ", "", line.rstrip("\n"))
    if line.startswith("KURT-SHOT-BEGIN "):
        name, buf = line.split(" ", 1)[1].strip(), []
    elif line.startswith("KURT-SHOT-END ") and name:
        with open(os.path.join(out, name if "." in name else name + ".jpg"), "wb") as f:
            f.write(base64.b64decode("".join(buf)))
        print(name)
        name = None
    elif name:
        buf.append(line.strip())
