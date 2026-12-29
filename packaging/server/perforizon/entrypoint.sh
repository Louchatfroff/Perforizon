#!/bin/sh
cd /home/container || exit 1
INTERNAL_IP=$(ip route get 1 2>/dev/null | awk '{print $(NF-2);exit}')
export INTERNAL_IP
if [ -z "${STARTUP:-}" ]; then
  exec /opt/perforizon/start.sh
fi
PARSED=$(printf '%s' "$STARTUP" | sed -e 's/{{/${/g' -e 's/}}/}/g' | eval echo "$(cat -)")
exec env ${PARSED}
