#!/bin/bash
# Licensing and updates, end to end, against local stand-ins. Uses throwaway signing keys and
# a copy of the app, so nothing real is contacted or replaced. It never deletes a folder.
# Usage: e2e/sales.sh <path-to-debug-binary> <new-output-dir>
set -u
BIN="${1:?binary}"; DEST="${2:?output dir}"
mkdir "$DEST" || { echo "$DEST must not exist yet"; exit 1; }
OUT="$(cd "$DEST" && pwd -P)" || exit 1
[ -n "$OUT" ] || exit 1
ROOT="$(cd "$(dirname "$0")/.." && pwd)" || exit 1
PORT=18477; W="$OUT/www"; H="$OUT/home"
mkdir -p "$W" "$H/Documents" "$H/.Trash" "$OUT/tmp"

bundle() {
  local contents="$1/NEXUS.app/Contents"
  mkdir -p "$contents/MacOS"
  cp "$BIN" "$contents/MacOS/nexus"
  plutil -create xml1 "$contents/Info.plist"
  plutil -insert CFBundleExecutable -string nexus "$contents/Info.plist"
  plutil -insert CFBundleIdentifier -string app.nexus.platform "$contents/Info.plist"
  plutil -insert CFBundleName -string NEXUS "$contents/Info.plist"
  plutil -insert CFBundleShortVersionString -string "$2" "$contents/Info.plist"
}
bundle "$OUT/app" 0.1.0
bundle "$OUT/new" 9.9.9
echo new > "$OUT/new/NEXUS.app/Contents/marker"
COPYFILE_DISABLE=1 tar -C "$OUT/new" -czf "$W/good.tar.gz" NEXUS.app
cp "$W/good.tar.gz" "$W/tampered.tar.gz"
printf 'x' >> "$W/tampered.tar.gz"

cd "$ROOT" || exit 1
for k in right wrong; do
  pnpm -s tauri signer generate --ci -p test -w "$OUT/$k.key" > /dev/null 2>&1
  pnpm -s tauri signer sign -f "$OUT/$k.key" -p test "$W/good.tar.gz" > /dev/null 2>&1
  mv "$W/good.tar.gz.sig" "$OUT/$k.sig" || exit 1
done

feed() {
  printf '{"version":"%s","notes":"n","platforms":{"darwin-universal":{"url":"http://127.0.0.1:%s/%s","signature":"%s"}}}' \
    "$1" "$PORT" "$2" "$(cat "$OUT/$3.sig")" > "$W/latest.json"
}
start() {
  python3 "$ROOT/e2e/sales-server.py" "$W" "$PORT" & SRV=$!
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    curl -s -o /dev/null "http://127.0.0.1:$PORT/x" && return
    /bin/sleep 0.1
  done
}
trap 'kill $SRV 2>/dev/null; rm -f "$OUT/right.key" "$OUT/wrong.key"' EXIT
start

echo precious > "$H/Documents/victim.txt"
echo undo > "$H/.Trash/undo.txt"
D="$H/Library/Application Support/app.nexus.platform"
mkdir -p "$D"
for f in "$ROOT"/src-tauri/migrations/*.sql; do sqlite3 "$D/nexus.db" < "$f"; done
NOW="$(date +%s)"; INO="$(stat -f %i "$H/.Trash/undo.txt")"
sqlite3 "$D/nexus.db" "PRAGMA user_version = 2;
INSERT INTO settings VALUES ('license_state', '{\"trial_started\":$(((NOW - 20 * 86400) * 1000))}'), ('app', '{\"onboarded\":true}');
INSERT INTO cleanup_runs (id, source, started_at, finished_at, dry_run, mode, status) VALUES (1, 'seed', ${NOW}000, ${NOW}000, 0, 'trash', 'completed');
INSERT INTO cleanup_items (run_id, path, size, action, outcome, trashed_to, identity)
VALUES (1, '$H/Documents/undo.txt', 5, 'trash', 'trashed', '$H/.Trash/undo.txt', '$INO:false');"

A="$OUT/app/NEXUS.app"; LOG="$OUT/run.log"
HOME="$H" TMPDIR="$OUT/tmp/" NEXUS_E2E_SCRIPT="$ROOT/e2e/sales.js" \
  NEXUS_POLAR_ORG=test-org NEXUS_POLAR_BENEFIT=ben NEXUS_POLAR_API="http://127.0.0.1:$PORT" \
  NEXUS_UPDATE_URL="http://127.0.0.1:$PORT/latest.json" NEXUS_UPDATE_PUBKEY="$(cat "$OUT/right.key.pub")" \
  "$A/Contents/MacOS/nexus" > "$LOG" 2>&1 & P=$!

SEEN=0; fail=0; DOWN=0
handle() {
  case "$1" in
    "MODE down") kill "$SRV"; wait "$SRV" 2>/dev/null; DOWN=1 ;;
    "MODE update-tampered") feed 9.9.9 tampered.tar.gz right ;;
    "MODE update-wrongkey") feed 9.9.9 good.tar.gz wrong ;;
    "MODE update-older") feed 0.0.1 good.tar.gz right ;;
    "MODE update-good") feed 9.9.9 good.tar.gz right ;;
    "MODE "*) if [ "$DOWN" = 1 ]; then start; DOWN=0; fi; curl -s -X PUT -d '' "http://127.0.0.1:$PORT/${1#MODE }" ;;
    ASSERT_OLD)
      if [ -e "$A/Contents/marker" ]; then echo "FAIL a refused update changed the app"; fail=1
      else echo "PASS the app is unchanged after a refused update"; fi ;;
    *) echo "$1" ;;
  esac
}
drain() {
  local n; n="$(wc -l < "$LOG" | tr -d ' ')"
  while [ "$SEEN" -lt "$n" ]; do SEEN=$((SEEN + 1)); handle "$(sed -n "${SEEN}p" "$LOG")"; done
}
for _ in $(seq 1 600); do kill -0 "$P" 2>/dev/null || break; drain; /bin/sleep 0.2; done
kill "$P" 2>/dev/null; wait "$P"; CODE=$?
drain

ok() { if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: $2"; fail=1; fi; }
ok "the signed update replaced the app" "$(cat "$A/Contents/marker" 2>/dev/null)" new
ok "Undo restored the file on disk" "$(cat "$H/Documents/undo.txt" 2>/dev/null)" undo
ok "the wrong product's place was given back" "$(grep -c 'deactivate.*OTHER' "$W/calls.log")" 1
ok "no host or user name was sent" "$(grep -ciE "$(id -un)|$(hostname -s)" "$W/calls.log")" 0
echo "exit=$CODE disk=$fail"
[ "$CODE" = 0 ] && [ "$fail" = 0 ]
