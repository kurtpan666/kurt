#!/bin/bash
# Launches the built application, which walks through its main screens and
# saves a picture of each (KURT_SNAPSHOT_DIR), then quits. The pictures are
# also printed into the log as small JPEGs in base64, between markers, so
# that they can be read where artifacts cannot be downloaded. Fails when
# the application crashes, never finishes, or says that something is wrong.
set -uo pipefail
cd "$(dirname "$0")/.."
SHOTS="$(pwd)/build/shots"
rm -rf "$SHOTS"
mkdir -p "$SHOTS"
APP="build/Kurt.app"
export KURT_DATA="$(mktemp -d)/kurt"
export KURT_SNAPSHOT_DIR="$SHOTS"
# A page in the place of a site that gives its papers to people only.
SITE="$(mktemp -d)"
cp ../examples/desk/paper.pdf "$SITE/paper.pdf"
cat > "$SITE/check.html" <<'HTML'
<!doctype html><meta charset="utf-8"><title>One moment</title>
<body style="font: 16px -apple-system; max-width: 34em; margin: 90px auto; color: #333">
<h2>Are you a person?</h2>
<p>This page stands for the check that some sites make before they give out a paper.</p>
<p><a href="paper.pdf">I am a person</a></p>
HTML
PORT=8765
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$SITE" > /dev/null 2>&1 &
SERVER=$!
# Nobody asks the real Claude here: a program answers in its place.
python3 scripts/claude-standin.py "$((PORT + 1))" 6 > "$SHOTS/claude.log" 2>&1 &
CLAUDE=$!
trap 'kill "$SERVER" "$CLAUDE" 2>/dev/null' EXIT
export KURT_SNAPSHOT_SITE="http://127.0.0.1:$PORT"
export ANTHROPIC_BASE_URL="http://127.0.0.1:$((PORT + 1))" ANTHROPIC_API_KEY="only-for-the-stand-in"
export KURT_SNAPSHOT_LINKS="$(pwd)/scripts/links.pdf"
"$APP/Contents/MacOS/Kurt" > "$SHOTS/stdout.log" 2> "$SHOTS/stderr.log" &
PID=$!
STATUS=0
# It has 420 seconds, and hangs when it says nothing for 90 of them.
QUIET=0; SAID=""
for i in $(seq 1 210); do
  sleep 2
  if ! kill -0 "$PID" 2>/dev/null; then wait "$PID"; STATUS=$?; break; fi
  NOW="$(ls -l "$SHOTS")"
  if [[ "$NOW" == "$SAID" ]]; then QUIET=$((QUIET + 2)); else QUIET=0; SAID="$NOW"; fi
  [[ "$QUIET" -lt 90 ]] || break
done
if kill -0 "$PID" 2>/dev/null; then
  screencapture -x "$SHOTS/shot-zz-timeout.png" 2>/dev/null || true
  echo "--- what the main thread does"
  sudo -n sample "$PID" 2 -file "$SHOTS/sample.txt" > /dev/null 2>&1
  sed -n '/^Call graph/,$p' "$SHOTS/sample.txt" | cut -c1-240 | head -150
  kill "$PID"; wait "$PID" 2>/dev/null
  STATUS=124
fi
[[ "$STATUS" -le 128 ]] || python3 scripts/crash.py 25 || true
[[ -f "$SHOTS/done" ]] || { echo "the application did not finish its pictures"; [[ "$STATUS" == 0 ]] && STATUS=1; }
grep '^snapshots: wrong' "$SHOTS/stderr.log" && STATUS=1
# One exception is thrown on purpose.
grep '^snapshots: exception' "$SHOTS/stderr.log" | grep -v KurtSmokeRun && STATUS=1
grep -qs '^% Typed last' "$KURT_DATA/desk/kurt-example/paper.tex" || { echo "what was typed last was not saved"; STATUS=1; }
echo "exit status: $STATUS"
echo "--- stderr"; grep '^snapshots:' "$SHOTS/stderr.log"; echo "--- its end"; tail -160 "$SHOTS/stderr.log" | cut -c1-260
echo "--- what Claude was asked"; cat "$SHOTS/claude.log"
ls -la "$SHOTS"
for f in "$SHOTS"/shot-*.png; do
  [[ -f "$f" ]] || continue
  name="$(basename "$f" .png)"
  sips -Z 1800 -s format jpeg -s formatOptions 74 "$f" --out "$SHOTS/$name.jpg" >/dev/null 2>&1 || continue
  echo "KURT-SHOT-BEGIN $name"
  base64 -b 120 -i "$SHOTS/$name.jpg"
  echo "KURT-SHOT-END $name"
done
if [[ -f build/AppIcon-1024.png && -n "${KURT_PRINT_ICON:-1}" ]]; then
  sips -Z 512 build/AppIcon-1024.png --out "$SHOTS/icon.png" >/dev/null 2>&1
  echo "KURT-SHOT-BEGIN icon.png"
  base64 -b 120 -i "$SHOTS/icon.png"
  echo "KURT-SHOT-END icon.png"
fi
for r in ~/Library/Logs/DiagnosticReports/*Kurt*; do
  [[ -f "$r" ]] || continue
  echo "--- crash report $r"; head -120 "$r"
done
[[ "$STATUS" == 0 ]]
