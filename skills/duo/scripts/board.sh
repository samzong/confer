#!/usr/bin/env bash
set -euo pipefail

SKILL_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ASSETS_DIR="$SKILL_DIR/assets"
STATE_ROOT="${XDG_STATE_HOME:-$HOME/.local/state}/duo"
META_FILE="$STATE_ROOT/.board-server.json"
LOG_FILE="$STATE_ROOT/.board-gofs.log"
DEFAULT_PORT="${DUO_BOARD_PORT:-47321}"

mkdir -p "$STATE_ROOT"

is_healthy() {
  local port="$1"
  local html listing
  html="$(curl --fail --silent --max-time 1 "http://127.0.0.1:${port}/board/index.html" 2>/dev/null)" || return 1
  [[ "$html" == *"<title>Duo</title>"* || "$html" == *"<title>Wave-DAG</title>"* ]] || return 1
  listing="$(curl --fail --silent --max-time 1 -H "Accept: application/json" "http://127.0.0.1:${port}/duo/" 2>/dev/null)" || return 1
  [[ "$listing" == *'"files"'* ]] || return 1
}

read_meta() {
  [[ -f "$META_FILE" ]] || return 1
  python3 - "$META_FILE" <<'PY'
import json, sys
try:
    d = json.load(open(sys.argv[1]))
    print(f"{int(d['pid'])} {int(d['port'])}")
except Exception:
    sys.exit(1)
PY
}

print_url() {
  local port="$1" slug="$2"
  if [[ -n "$slug" ]]; then
    echo "http://127.0.0.1:${port}/board/index.html?slug=${slug}"
  else
    echo "http://127.0.0.1:${port}/board/index.html"
  fi
}

stop_server() {
  if meta="$(read_meta 2>/dev/null)"; then
    local pid="${meta%% *}"
    if kill -0 "$pid" 2>/dev/null; then
      kill "$pid" 2>/dev/null || true
    fi
  fi
  rm -f "$META_FILE"
}

case "${1:-}" in
  --stop)
    stop_server
    echo "stopped"
    exit 0
    ;;
  --status)
    if meta="$(read_meta 2>/dev/null)"; then
      pid="${meta%% *}"
      port="${meta##* }"
      if kill -0 "$pid" 2>/dev/null && is_healthy "$port"; then
        print_url "$port" ""
        exit 0
      fi
    fi
    echo "offline"
    exit 1
    ;;
esac

SLUG="${1:-}"

if meta="$(read_meta 2>/dev/null)"; then
  pid="${meta%% *}"
  port="${meta##* }"
  if kill -0 "$pid" 2>/dev/null && is_healthy "$port"; then
    print_url "$port" "$SLUG"
    exit 0
  fi
fi

if is_healthy "$DEFAULT_PORT"; then
  print_url "$DEFAULT_PORT" "$SLUG"
  exit 0
fi

TARGET_PORT="$DEFAULT_PORT"
if lsof -iTCP:"$DEFAULT_PORT" -sTCP:LISTEN -t >/dev/null 2>&1; then
  TARGET_PORT=0
fi

command -v gofs >/dev/null 2>&1 || {
  echo "error: gofs executable not found on PATH" >&2
  exit 1
}

: >"$LOG_FILE"
nohup gofs --host 127.0.0.1 --port "$TARGET_PORT" \
  -d "/board:${ASSETS_DIR}:ro:Board" \
  -d "/duo:${STATE_ROOT}:ro:DuoState" \
  >"$LOG_FILE" 2>&1 </dev/null &
NEW_PID=$!

ACTUAL_PORT=""
for _ in $(seq 1 30); do
  if ! kill -0 "$NEW_PID" 2>/dev/null; then
    cat "$LOG_FILE" >&2
    exit 1
  fi
  if [[ -z "$ACTUAL_PORT" ]]; then
    ACTUAL_PORT="$(sed -nE 's/.*Server listener created.*address=127\.0\.0\.1:([0-9]+).*/\1/p' "$LOG_FILE" | head -n 1)"
  fi
  if [[ -n "$ACTUAL_PORT" ]] && is_healthy "$ACTUAL_PORT"; then
    python3 - "$META_FILE" "$NEW_PID" "$ACTUAL_PORT" <<'PY'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
p.write_text(json.dumps({"pid": int(sys.argv[2]), "port": int(sys.argv[3])}) + "\n")
PY
    print_url "$ACTUAL_PORT" "$SLUG"
    exit 0
  fi
  sleep 0.1
done

kill "$NEW_PID" 2>/dev/null || true
cat "$LOG_FILE" >&2
exit 1
