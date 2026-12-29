#!/bin/sh
cd /home/container || exit 1
PORT="${SERVER_PORT:-25565}"
flag() { case "$1" in true) echo true ;; *) echo false ;; esac; }
if [ ! -f server.toml ]; then
  horizon-server init --yes --port "$PORT" || exit 1
fi
sed -i "s/^port = .*/port = $PORT/" server.toml
horizon-server config set "bedrock.friends=$(flag "${BEDROCK_FRIENDS:-false}")" "ngrok.enabled=$(flag "${NGROK_ENABLED:-false}")" >/dev/null || exit 1
if [ -n "${NGROK_TOKEN:-}" ]; then
  printf '%s\n' "$NGROK_TOKEN" | horizon-server ngrok-token set || exit 1
fi
unset NGROK_TOKEN
exec horizon-server run
