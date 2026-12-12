#!/usr/bin/env bash
# Build and install a committed revision of sb on a server, then restart its services.
#   scripts/deploy-server.sh <ssh-host> [git-ref]     (default ref: HEAD)
# The source is built on the server (its libc may be older than this machine's).
# Needs on the server: rustup (cargo), a C toolchain and rsync.
set -euo pipefail
host=${1:?usage: scripts/deploy-server.sh <ssh-host> [git-ref]}
ref=${2:-HEAD}
cd "$(git rev-parse --show-toplevel)"
rev=$(git rev-parse --short "$ref")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git archive "$ref" | tar -x -C "$tmp"
echo "→ sending $rev to $host"
ssh -o ClearAllForwardings=yes "$host" mkdir -p src/second-brain
rsync -a --delete -e "ssh -o ClearAllForwardings=yes" "$tmp/" "$host:src/second-brain/"
ssh -o ClearAllForwardings=yes "$host" bash -s "$rev" <<'REMOTE'
set -euo pipefail
. "$HOME/.cargo/env" 2>/dev/null || true
cd ~/src/second-brain
echo "→ building $1"
cargo install --path . --locked --quiet
for unit in second-brain second-brain-web; do
  if systemctl --user is-enabled --quiet "$unit" 2>/dev/null; then
    systemctl --user restart "$unit" && echo "→ restarted $unit"
  fi
done
sb --version 2>/dev/null || true
REMOTE
