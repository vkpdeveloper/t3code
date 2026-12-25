#!/usr/bin/env bash
# Runs a command against a throwaway T3 server with its own empty home, then stops that server.
# The command sees T3_URL and T3_TOKEN. The developer's real ~/.t3 is never touched.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
home=$(mktemp -d "${TMPDIR:-/tmp}/t3-rune-home.XXXXXX")
port=$(node -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
export T3_URL="http://127.0.0.1:$port" T3_TOKEN="rune-test-$(node -p 'crypto.randomUUID()')"
printf '{"mode":"desktop","noBrowser":true,"port":%s,"t3Home":"%s","host":"127.0.0.1","desktopBootstrapToken":"%s","tailscaleServeEnabled":false,"tailscaleServePort":443}\n' \
  "$port" "$home" "$T3_TOKEN" > "$home/bootstrap.json"
# Run from inside T3 Code, the shell carries the live server's port and settings. Drop them all.
while read -r name; do unset "$name"; done < <(compgen -e | grep -E '^(T3|T3CODE|OTEL)_' | grep -vxE 'T3_(URL|TOKEN)' || true)
# Nor should a test server hold the developer's own keys.
while read -r name; do unset "$name"; done < <(compgen -e | grep -E '(API_KEY|AUTH_TOKEN|ACCESS_TOKEN|OAUTH_TOKEN|SECRET)$' || true)
# On a busy machine the server can give up on the bootstrap line and use ~/.t3, so HOME moves too.
HOME="$home" T3CODE_HOME="$home" T3CODE_TELEMETRY_ENABLED=false \
  node "$root/apps/server/src/bin.ts" --bootstrap-fd 3 3< "$home/bootstrap.json" > "$home/server.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; rm -rf "$home"' EXIT
for _ in $(seq 1 100); do
  curl -sf -m 1 "$T3_URL/.well-known/t3/environment" > /dev/null && ready=1 && break
  kill -0 "$server" 2>/dev/null || break
  sleep 0.3
done
[ "${ready:-}" ] || { echo "the test server did not start:" >&2; tail -20 "$home/server.log" >&2; exit 1; }
[ -n "$(find "$home" -name 'statev2.sqlite' -print -quit 2>/dev/null || true)" ] || { echo "the test server is not using $home" >&2; exit 1; }
export T3CODE_RUNE_STATE_DIR="$home/desktop"
"$@"
