#!/usr/bin/env bash
set -euo pipefail

HUTR_ORIGIN="${HUTR_ORIGIN:-}"
HUTR_TOKEN="${HUTR_TOKEN:-}"
HUTR_PID=""

hutr_init() {
  HUTR_ORIGIN="${1%/}"
  HUTR_TOKEN="$2"
}

hutr_launch() {
  local binary="$1"
  local data_dir="${2:-}"
  local headless="${3:-1}"
  local line
  local env_args=("HUTR_PORT=0" "HUTR_HEADLESS=${headless}")
  if [[ -n "$data_dir" ]]; then
    env_args+=("HUTR_DATA_DIR=${data_dir}")
  fi
  local fifo
  fifo="$(mktemp -u)"
  mkfifo "$fifo"
  env "${env_args[@]}" "$binary" --serve-only >"$fifo" &
  HUTR_PID="$!"
  IFS= read -r line <"$fifo"
  rm -f "$fifo"
  if [[ "$line" =~ ^Hutr\ Browser:\ (http://127\.0\.0\.1:[0-9]{1,5})/#([0-9a-f]{64})$ ]]; then
    HUTR_ORIGIN="${BASH_REMATCH[1]}"
    HUTR_TOKEN="${BASH_REMATCH[2]}"
  else
    hutr_stop_daemon
    echo "Unexpected Hutr startup output" >&2
    return 1
  fi
}

hutr_stop_daemon() {
  if [[ -n "$HUTR_PID" ]]; then
    kill "$HUTR_PID" 2>/dev/null || true
    wait "$HUTR_PID" 2>/dev/null || true
    HUTR_PID=""
  fi
}

hutr_call() {
  local payload="$1"
  if [[ -z "$HUTR_ORIGIN" || -z "$HUTR_TOKEN" ]]; then
    echo "Set HUTR_ORIGIN and HUTR_TOKEN" >&2
    return 1
  fi
  curl -fsS -X POST "${HUTR_ORIGIN%/}/api/v1" \
    -H "Authorization: Bearer ${HUTR_TOKEN}" \
    -H "Content-Type: application/json" \
    --data "$payload"
}

hutr_json_escape() {
  local s="$1"
  if command -v jq >/dev/null 2>&1; then
    jq -Rn --arg v "$s" '$v'
  else
    s="${s//\\/\\\\}"
    s="${s//\"/\\\"}"
    s="${s//$'\n'/\\n}"
    s="${s//$'\r'/\\r}"
    s="${s//$'\t'/\\t}"
    printf '"%s"' "$s"
  fi
}

hutr_list_profiles() {
  hutr_call '{"method":"list_profiles"}'
}

hutr_create_profile() {
  local name="$1"
  local runtime="${2:-local}"
  hutr_call "{\"method\":\"save\",\"entity\":\"profile\",\"value\":{\"name\":$(hutr_json_escape "$name"),\"settings\":{\"runtime\":$(hutr_json_escape "$runtime")}}}"
}

hutr_quick_create_profile() {
  local os_name="${1:-}"
  local browser="${2:-}"
  local name="${3:-}"
  local spec='{"disposable":false'
  if [[ -n "$os_name" ]]; then
    spec+=",\"os\":$(hutr_json_escape "$os_name")"
  fi
  if [[ -n "$browser" ]]; then
    spec+=",\"browser\":$(hutr_json_escape "$browser")"
  fi
  if [[ -n "$name" ]]; then
    spec+=",\"name\":$(hutr_json_escape "$name")"
  fi
  spec+='}'
  hutr_call "{\"method\":\"quick_create_profile\",\"spec\":${spec}}"
}

hutr_duplicate_profile() {
  hutr_call "{\"method\":\"duplicate_profile\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_delete_profile() {
  local id="$1"
  local wipe="${2:-false}"
  hutr_call "{\"method\":\"delete_profile\",\"id\":$(hutr_json_escape "$id"),\"wipeDisk\":${wipe}}"
}

hutr_start_profile() {
  local id="$1"
  local headless="${2:-true}"
  hutr_call "{\"method\":\"start\",\"id\":$(hutr_json_escape "$id"),\"headless\":${headless}}"
}

hutr_stop_profile() {
  hutr_call "{\"method\":\"stop\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_list_presets() {
  hutr_call '{"method":"list_presets"}'
}

hutr_get_cookies() {
  hutr_call "{\"method\":\"get_cookies\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_import_cookies_text() {
  local id="$1"
  local text="$2"
  hutr_call "{\"method\":\"import_cookies_text\",\"id\":$(hutr_json_escape "$id"),\"text\":$(hutr_json_escape "$text")}"
}

hutr_export_cookies() {
  local id="$1"
  local fmt="${2:-json}"
  hutr_call "{\"method\":\"export_cookies\",\"id\":$(hutr_json_escape "$id"),\"format\":$(hutr_json_escape "$fmt")}"
}

hutr_clear_cookies() {
  hutr_call "{\"method\":\"clear_cookies\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_list_tabs() {
  hutr_call "{\"method\":\"list_tabs\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_open_tab() {
  local id="$1"
  local url="${2:-}"
  local background="${3:-false}"
  local payload="{\"method\":\"open_tab\",\"id\":$(hutr_json_escape "$id"),\"background\":${background}"
  if [[ -n "$url" ]]; then
    payload+=",\"url\":$(hutr_json_escape "$url")"
  fi
  payload+='}'
  hutr_call "$payload"
}

hutr_activate_tab() {
  hutr_call "{\"method\":\"activate_tab\",\"id\":$(hutr_json_escape "$1"),\"tab\":$(hutr_json_escape "$2")}"
}

hutr_close_tab() {
  hutr_call "{\"method\":\"close_tab\",\"id\":$(hutr_json_escape "$1"),\"tab\":$(hutr_json_escape "$2")}"
}

hutr_cdp_call() {
  local id="$1"
  local method="$2"
  local params="${3:-{}}"
  local tab="${4:-}"
  local payload="{\"method\":\"cdp_call\",\"id\":$(hutr_json_escape "$id"),\"cdpMethod\":$(hutr_json_escape "$method"),\"params\":${params}"
  if [[ -n "$tab" ]]; then
    payload+=",\"tab\":$(hutr_json_escape "$tab")"
  fi
  payload+='}'
  hutr_call "$payload"
}

hutr_check_proxy() {
  hutr_call "{\"method\":\"check_proxy\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_probe_proxy_ip() {
  hutr_call "{\"method\":\"probe_proxy_ip\",\"id\":$(hutr_json_escape "$1")}"
}

hutr_journal() {
  local filter="${1:-{}}"
  hutr_call "{\"method\":\"journal\",\"filter\":${filter}}"
}

if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
  cmd="${1:-}"
  shift || true
  case "$cmd" in
    list-profiles) hutr_list_profiles ;;
    quick-create) hutr_quick_create_profile "${1:-}" "${2:-}" "${3:-}" ;;
    start) hutr_start_profile "$1" "${2:-true}" ;;
    stop) hutr_stop_profile "$1" ;;
    list-tabs) hutr_list_tabs "$1" ;;
    open-tab) hutr_open_tab "$1" "${2:-}" "${3:-false}" ;;
    get-cookies) hutr_get_cookies "$1" ;;
    cdp) hutr_cdp_call "$1" "$2" "${3:-{}}" "${4:-}" ;;
    call) hutr_call "$1" ;;
    *)
      echo "Usage: hutr.sh <list-profiles|quick-create|start|stop|list-tabs|open-tab|get-cookies|cdp|call> [args...]" >&2
      exit 1
      ;;
  esac
fi
