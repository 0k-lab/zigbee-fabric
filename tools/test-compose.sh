#!/bin/sh
# Run the packaged setup with a separate test broker in a networkless namespace.
set -eu
umask 077
cd "$(dirname "$0")/.."
src=$PWD
kit=zigbee-fabric-linux-${1:?expected architecture}
work=$(mktemp -d "$PWD/build/compose.XXXXXXXX")
export COMPOSE_PROJECT_NAME="fabric-test-$$"
export COMPOSE_FILE=compose.yaml:isolated.yaml
image="zigbee-fabric:$COMPOSE_PROJECT_NAME"
tar -xzf "build/release/$kit.tar.gz" -C "$work"
cd "$work/$kit/docker"
mkdir fixture
cat > isolated.yaml <<END
services:
  broker:
    image: $image
    network_mode: none
    sysctls: {net.ipv4.ip_nonlocal_bind: 1}
    user: "$(id -u):$(id -g)"
    working_dir: /fixture
    volumes:
      - ./fixture:/fixture
      - ./state/z2m/configuration.yaml:/config.json:ro
      - $src/integrations/systemd/test-broker.cjs:/broker.cjs:ro
      - $src/build/zigbee2mqtt:/test-client:ro
    command: [node, /broker.cjs, /test-client, "0x\${FABRIC_EUI}", /config.json]
  init:
    image: $image
  coordinator:
    image: $image
    network_mode: service:broker
  zigbee2mqtt:
    image: $image
    network_mode: service:broker
  observer:
    image: $image
    network_mode: service:broker
  panel:
    image: $image
    network_mode: service:broker
END
cleanup() {
    docker compose --profile panel down --timeout 10 >/dev/null 2>&1 || :
    docker image rm "$image" >/dev/null 2>&1 || :
    rm -rf "$work"
}
trap cleanup EXIT
setup() {
    printf 'synthetic\nsynthetic-view\n' | sh setup.sh 10.2.3.4 \
        --router-eui 0200000000000002 --router-nwk 3141 --router-ip 10.2.3.5 \
        --mqtt-server mqtt://127.0.0.1:28884 --mqtt-user fabric-test \
        --base-topic test/zigbee2mqtt --panel-user "$1"
}
if setup fabric-test >rejected 2>&1; then exit 1; fi
grep -F "separate read-only panel account" rejected
test ! -e state && test ! -e .env
setup fabric-view
if setup fabric-view; then exit 1; fi
python3 - <<'PY'
import json, pathlib, re
for name in ('.env','panel.json','state/z2m/configuration.yaml'):
    assert pathlib.Path(name).stat().st_mode & 0o077 == 0
assert re.search(r'^FABRIC_EUI=02[0-9a-f]{14}$', pathlib.Path('.env').read_text(), re.M)
assert json.loads(pathlib.Path('panel.json').read_text())['user']=='fabric-view'
PY
docker compose exec -T panel python3 -IB - <<'PY'
import json,time,urllib.request
for _ in range(60):
    try:
        url='http://127.0.0.1:8787/'
        s=json.load(urllib.request.urlopen(url+'stats',timeout=2))['stats']
        if s['inventory_ok'] and len(s['points'])==1 and 'coordinator' in s['ap_tables']:
            assert 'Zigbee Fabric' in urllib.request.urlopen(url,timeout=2).read().decode()
            break
    except OSError:
        pass
    time.sleep(1)
else:
    raise SystemExit("Panel inventory or observer unavailable")
PY
test -f fixture/verified
echo "Packaged setup, separate broker accounts, closed admission and panel OK"
