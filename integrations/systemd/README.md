# Install Path 1 in a fresh Debian LXC

Use a dedicated unprivileged Debian 13 amd64 systemd guest with Python 3,
a stable private IPv4 address, durable storage and trusted local users.
Restrict UDP 19790 to the test AP network. Reserve TCP 9999 and 1883
for loopback. The package provisions a **new** test PAN with the original
`ziggurat` coordinator. Never install it over an existing broker or saved
Zigbee state. The [transferred pilot](../../docs/operations.md#transferred-pan)
runs on standalone `fabric-coordinator`. Never restart its retired owner
or replay the old snapshot.

## Prepare the package

From the repository root on the build host, use the
[build prerequisites](../../tools/README.md) and the verified Linux x64
executable from [Node 24.24.0](https://nodejs.org/dist/v24.24.0/).
The installer checks the extracted binary's SHA-256. Keep this local
lab package private. Review licenses before redistribution.

```sh
sh tools/test-client.sh
sh tools/build-linux.sh --amd64
export NODE_LINUX_X64=/path/to/node-v24.24.0-linux-x64/bin/node
sh integrations/systemd/stage.sh build/guest
```

Staging copies the tested client without the test broker or its
development-only dependencies. The guest uses Mosquitto.

Copy the complete `build/guest` directory to the guest over an
authenticated channel. The included checksum detects transfer errors.
Verify the package origin separately.

## First installation

As root in the transferred directory, replace all sample values.
Use the AP's actual EUI, a distinct coordinator EUI, a free short
address and both reserved guest and AP addresses. The guest needs
access to Debian repositories for Mosquitto and libstdc++.

```sh
sh install.sh init 0200000000000001 --coordinator-ip 10.2.3.4 \
  --router-eui 0200000000000002 --router-nwk 3141 --router-ip 10.2.3.5
```

The installer creates a new AP kit under `/var/lib/ziggurat/<router-eui>`.
Keep the directory private. No radio is provisioned by the installer.
Zigbee2MQTT uses the [lighting policy](../zigbee2mqtt/README.md#lighting-on-the-linux-coordinator)
and a separate data directory. The web frontend is off.

Add `--ha` to **init** only to enable Home Assistant discovery for a
trusted local test client. Use the separate credentials in
`/etc/zigbee-fabric/ha-login` and discovery prefix `ziggurat_<eui>_ha`.
The MQTT base topic is `ziggurat_<eui>`. HA can read the test topics and
write status and single-level device or group set/get topics. It cannot
publish discovery configuration or bridge requests. The broker accepts
authenticated local connections only. Remote HA requires a separately
secured connection.

## Observe the test PAN

The [observer](ziggurat-observer@.service) starts with the guest under
its own account. It reads via loopback, with no SSH tunnel, MQTT password
or Zigbee key. It records events as they arrive and requests neighbor
and route tables every five minutes. These queries generate traffic.
Read the private journal as root.

```sh
tail -F /var/lib/ziggurat-observer/observations.jsonl
```

The journal keeps up to four 4 MiB files, newest first (current, then
`.1` to `.3`). Device and AP aliases are stable hashes. A missing child
in two complete sweeps is evidence of table absence. Silence alone
cannot establish downtime. Look for `gap`, `interrupted` and session
boundaries when interpreting coverage. Systemd restarts the observer
after 15 seconds on disconnect or after each 24-hour session. Summaries
count from the current session start.

Use `route_change` for a router's next hop and `parent_change` for
a child's parent. Short transitions between surveys can go unseen.
As root, compare the [AP registry](../../docs/operations.md#ap-registry)
with the running coordinator under the fabric account.

```sh
base=/opt/zigbee-fabric
runuser -u ziggurat -- env PATH="$base/bin:/usr/bin:/bin" \
  python3 -IB "$base/bin/ap-registry.py" --fabric /var/lib/ziggurat \
  check --client "$base/build/zigbee2mqtt"
```

The packaged `bin/latency.py` reads restricted pilot relay logs from
standard input. The default lighting policy does not emit these timings.
The same `bin/ap-registry.py` supports an encrypted
[cold coordinator backup](../../docs/operations.md#cold-coordinator-backup)
with OpenSSL 3 while the services are stopped.

## Upgrade

Build a new package into an empty directory. Transfer it as above.
Use the original coordinator EUI on the guest.

```sh
sh install.sh update 0200000000000001
systemctl status ziggurat@0200000000000001 ziggurat-z2m@0200000000000001 \
  ziggurat-observer@0200000000000001 mosquitto
```

The update checks the installation marker, stages a new release,
stops the observer, client and coordinator, switches the code symlink
and reloads the units. It preserves all data directories, MQTT credentials and
discovery settings. Inspect failures before retrying. Never downgrade
a state reader or restore old counters. See [recovery](../../docs/operations.md#restart-and-upgrade).

The [coordinator](ziggurat@.service) signals readiness after loading
state, reserving counters and binding the API. Check the [client](ziggurat-z2m@.service)
logs, MQTT bridge identity, admission status and an actual device read.
See [offline checks and remaining limits](../../docs/evidence/install.md).
