#!/bin/sh
# Start `sb serve` (web app + API + the daemon's schedule) with the token kept in
# $SB_HOME/data/secrets/api_token (0600). Used by the macOS LaunchAgent; runs by hand too.
set -eu
SB_HOME="${SB_HOME:-$HOME/second-brain}"
TOKEN_FILE="$SB_HOME/data/secrets/api_token"
if [ ! -s "$TOKEN_FILE" ]; then
  mkdir -p "$(dirname "$TOKEN_FILE")"
  (umask 077 && openssl rand -hex 24 > "$TOKEN_FILE")
  echo "new API token written to $TOKEN_FILE" >&2
fi
SB_API_TOKEN="$(cat "$TOKEN_FILE")"
export SB_HOME SB_API_TOKEN
exec "${SB_BIN:-sb}" serve "$@"
