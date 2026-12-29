#!/bin/sh
# First installation only, from the verified Linux kit.
set -eu
umask 077
cd "$(dirname "$0")"
fail() { echo "$*" >&2; exit 1; }
[ "$(id -u)" != 0 ] || fail "Use a non-root account with Docker access."
[ "$#" -gt 1 ] || fail "Usage: sh setup.sh HOST_IPV4 --router-ip IP --router-eui EUI --router-nwk NWK --mqtt-server URL [--mqtt-user USER] [--panel-user USER] [--base-topic TOPIC] [--ha]"
case "$1" in ''|*[!0-9.]*) fail "Expected host IPv4 address." ;; esac
for path in state .env panel.json; do
    if [ -e "$path" ] || [ -L "$path" ]; then
        fail "Found $path. Refusing to initialize again. Keep the existing PAN and configuration."
    fi
done
for var in FABRIC_UID FABRIC_GID FABRIC_IPV4 FABRIC_EUI; do
    if printenv "$var" >/dev/null; then fail "Unset $var before setup. Compose would override .env."; fi
done
docker compose version >/dev/null
# Locally administered unicast address, independent of any AP.
suffix=$(od -An -N7 -tx1 /dev/urandom | tr -d ' \n')
[ "${#suffix}" = 14 ] || fail "Cannot generate coordinator EUI."
set -C
mkdir -m 700 state
cat > .env <<ENV
COMPOSE_PROJECT_NAME=fabric-$suffix
FABRIC_UID=$(id -u)
FABRIC_GID=$(id -g)
FABRIC_IPV4=$1
FABRIC_EUI=02$suffix
ENV
# Preflight failures may be retried. Preserve even a partial PAN.
trap 'if rmdir state 2>/dev/null; then rm -f .env; fi' EXIT
shift
docker compose build coordinator
if [ -t 0 ]; then
    docker compose run --rm init "$@"
else
    docker compose run --rm -T init "$@"
fi
trap - EXIT
if [ -f state/panel.json ]; then
    ln state/panel.json panel.json
    rm state/panel.json
    echo 'COMPOSE_PROFILES=panel' >> .env
fi
docker compose up -d --no-build
docker compose ps
if [ -f panel.json ]; then
    echo 'Panel enabled at http://127.0.0.1:8787/ once the observer starts.'
fi
