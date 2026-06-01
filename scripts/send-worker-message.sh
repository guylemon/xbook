#!/usr/bin/env bash
set -euo pipefail

WORKER_PIPE="${WORKER_PIPE:-/home/grok/worker}"

usage() {
  echo "Usage: $(basename "$0") <message>" >&2
  exit 1
}

[[ $# -eq 1 ]] || usage

if ! command -v jq >/dev/null 2>&1; then
  echo "error: jq is required" >&2
  exit 1
fi

if [[ ! -p "$WORKER_PIPE" ]]; then
  echo "error: $WORKER_PIPE is not a named pipe" >&2
  exit 1
fi

jq -nc --arg payload "$1" '{payload:$payload}' >"$WORKER_PIPE"