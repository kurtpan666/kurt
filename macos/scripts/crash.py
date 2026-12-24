#!/usr/bin/env python3
"""Says where Kurt crashed, from the newest report that macOS wrote of it.

    crash.py SECONDS    waits that long for the report
"""
import glob, json, os, sys, time

end = time.time() + float(sys.argv[1])
found = []
while not found and time.time() < end:
    found = glob.glob(os.path.expanduser("~/Library/Logs/DiagnosticReports/Kurt*.ips"))
    time.sleep(1)
if not found:
    sys.exit("macOS wrote no report of a crash")
# The first line is a summary, the rest the report.
report = json.loads(open(max(found, key=os.path.getmtime)).read().split("\n", 1)[1])
e = report.get("exception", {})
print("crash:", e.get("type"), e.get("signal"), e.get("subtype", ""), report.get("termination", {}).get("indicator", ""))
for lines in report.get("asi", {}).values():
    print("crash:", *lines)
images = report["usedImages"]
thread = report["threads"][report["faultingThread"]]
print("crash: thread", thread.get("name") or thread.get("queue") or report["faultingThread"])
frames = [
    f"{images[f['imageIndex']].get('name', '?'):28} {f.get('symbol', hex(f['imageOffset']))} {f.get('sourceFile', '')}:{f.get('sourceLine', '')}".rstrip(" :")
    for f in thread["frames"]
]
# A recursion without end fills the report with the same few frames.
for f in frames[:70] + (["..."] + frames[-25:] if len(frames) > 95 else frames[70:]):
    print("   ", f)
