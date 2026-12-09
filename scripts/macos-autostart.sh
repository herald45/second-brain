#!/bin/sh
# Start `sb serve` at login on macOS (LaunchAgent), restarted if it stops.
#   scripts/macos-autostart.sh install     write the agent and start it
#   scripts/macos-autostart.sh uninstall   stop it and remove the agent
#   scripts/macos-autostart.sh status
# Logs: $SB_HOME/data/logs/serve.log. The web app answers on http://127.0.0.1:8787.
set -eu
LABEL="local.second-brain.serve"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
SB_HOME="${SB_HOME:-$HOME/second-brain}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
SB_BIN="${SB_BIN:-$(command -v sb || echo "$HOME/.cargo/bin/sb")}"
DOMAIN="gui/$(id -u)"

case "${1:-status}" in
install)
  [ -x "$SB_BIN" ] || { echo "sb not found: cargo install --path $REPO" >&2; exit 1; }
  mkdir -p "$HOME/Library/LaunchAgents" "$SB_HOME/data/logs"
  # The daemon calls `claude` and `git`: keep the PATH of this shell.
  cat > "$PLIST" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array><string>/bin/sh</string><string>$REPO/scripts/sb-serve.sh</string></array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>SB_HOME</key><string>$SB_HOME</string>
    <key>SB_BIN</key><string>$SB_BIN</string>
    <key>PATH</key><string>$PATH</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>30</integer>
  <key>StandardOutPath</key><string>$SB_HOME/data/logs/serve.log</string>
  <key>StandardErrorPath</key><string>$SB_HOME/data/logs/serve.log</string>
</dict>
</plist>
PL
  launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
  launchctl bootstrap "$DOMAIN" "$PLIST"
  echo "installed: $PLIST"
  ;;
uninstall)
  launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
  rm -f "$PLIST"
  echo "removed"
  ;;
status)
  launchctl print "$DOMAIN/$LABEL" 2>/dev/null | grep -E "state|pid|last exit" || echo "not running"
  ;;
*)
  echo "usage: $0 install|uninstall|status" >&2
  exit 2
  ;;
esac
