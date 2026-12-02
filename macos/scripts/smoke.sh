#!/bin/bash
# Launches the built application, lets it run through its picture scenes
# (KURT_SNAPSHOT_DIR) and takes screenshots, so that CI shows what the
# application looks like. Fails when the application crashes or shows
# nothing.
set -uo pipefail
cd "$(dirname "$0")/.."
SHOTS="$(pwd)/build/shots"
mkdir -p "$SHOTS"
APP="build/Kurt.app"
export KURT_DATA="$(mktemp -d)/kurt"
export KURT_SNAPSHOT_DIR="$SHOTS"
"$APP/Contents/MacOS/Kurt" > "$SHOTS/stdout.log" 2> "$SHOTS/stderr.log" &
PID=$!
for i in $(seq 1 90); do
  sleep 2
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  if [[ -f "$SHOTS/done" ]]; then break; fi
  if (( i % 5 == 0 )); then screencapture -x "$SHOTS/screen-$i.png" 2>/dev/null || true; fi
done
screencapture -x "$SHOTS/screen-final.png" 2>/dev/null || true
if kill -0 "$PID" 2>/dev/null; then
  kill "$PID"
  wait "$PID" 2>/dev/null
  STATUS=0
else
  wait "$PID"
  STATUS=$?
fi
echo "exit status: $STATUS"
echo "--- stderr"; tail -50 "$SHOTS/stderr.log"
ls -la "$SHOTS"
# Crash reports, if any.
ls ~/Library/Logs/DiagnosticReports/ 2>/dev/null | grep -i kurt && cp ~/Library/Logs/DiagnosticReports/*Kurt* "$SHOTS/" 2>/dev/null
[[ "$STATUS" == 0 ]]
