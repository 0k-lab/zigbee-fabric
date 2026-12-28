# Install Path 1 in a fresh Debian LXC

Use a dedicated unprivileged Debian 13 amd64 or arm64 systemd guest with Python 3,
a stable private IPv4 address, durable storage and trusted local users.
Restrict UDP 19790 to the test AP network and TCP 9999 to loopback.
The alpha package creates a **new** channel 25 PAN with the standalone
Linux coordinator. Never install over existing Zigbee state.
Use an existing MQTT broker reachable from the guest. The installer
leaves broker packages, users, ACLs, listeners and services alone.
The [transferred pilot](../../docs/operations.md#transferred-pan)
runs on standalone `fabric-coordinator`. Never restart its retired owner
or replay the old snapshot.

## Prepare the package

For an existing archive, verify its origin and SHA-256 before extracting
on the matching architecture. Use the files in the extracted directory
for [installation](#first-installation). Keep lab packages private until
the [distribution review](../../docs/licenses.md) is complete.

To build from a clean repository with the [build prerequisites](../../tools/README.md#linux-alpha-archives),
choose `amd64` or `arm64`. The script verifies the Linux Node 24.24.0 archive,
builds both Rust binaries and runs the offline package check before writing
`build/release/zigbee-fabric-linux-<architecture>.tar.gz`.

```sh
sh tools/test-client.sh
sh tools/package-linux.sh amd64
```

The standalone package includes `fabric-coordinator`, the offline AP
provisioner, Node.js and Zigbee2MQTT 2.14.4 with the Fabric adapter.
Until upstream Zigbee2MQTT supports this adapter, install and upgrade
the bundled client together with Fabric. No separate Zigbee2MQTT setup
is needed. The test broker and private pilot data stay outside the package.
The same package supports [Docker Compose](../../docs/quick-start.md) on
a dedicated Linux host. Use a single deployment for each PAN.
See the [isolated rehearsal](../../docs/evidence/install.md#standalone-alpha-package).
For earlier labs, `sh integrations/systemd/stage.sh build/guest` with
`NODE_LINUX_X64` and the legacy binaries stages the original lighting policy.
Transfer the complete package over an authenticated channel.

## First installation

Start with a spare standalone SLZB-06Mg24U to leave the internal
hub radio untouched. For SMHUB Essential Slot 2, read the
[hub instructions](../../docs/radios.md#smhub-essential-slot-2)
before initialization. The following example uses the SLZB.

As root in the transferred directory, replace all sample values.
Use the SLZB radio's actual EUI, a distinct coordinator EUI, a free short
address and both reserved guest and AP addresses. The guest needs
access to Debian repositories for libstdc++. Give Zigbee2MQTT its own
credentials on the existing broker and an unused MQTT topic prefix.
Choose `mqtts://` with a certificate trusted by Node for encrypted transport.
Use plaintext `mqtt://` only on a trusted network. `localhost` refers to the
guest, even when the broker normally runs alongside another Zigbee2MQTT.

```sh
sh install.sh init 0200000000000001 --coordinator-ip 10.2.3.4 \
  --router-eui 0200000000000002 --router-nwk 3141 --router-ip 10.2.3.5 \
  --mqtt-server mqtts://broker.example.org:8883 --mqtt-user fabric \
  --base-topic zigbee2mqtt
```

With `--mqtt-user`, enter the password at the hidden prompt or redirect
one line from a private file on stdin. Keep credentials out of URLs and
arguments. Omit `--mqtt-user` only for a broker that allows anonymous
access. The client stores settings in its private
`/var/lib/zigbee2mqtt/configuration.yaml`. The observer receives no MQTT credentials.

Omit `--base-topic` for a separate `ziggurat_<eui>` prefix. Reuse
`zigbee2mqtt` only after stopping the previous publisher and checking
retained messages. Never run two bridges on the same prefix.
Allow the client to read and write under its prefix. Restrict other
publishers, especially writes to `bridge/request/#`.

The installer creates a new AP kit under `/var/lib/ziggurat/<router-eui>`.
Keep the directory private. No radio is provisioned by the installer.
Standalone initialization seals a new, empty v2 checkpoint, commits
it with the standalone state reader and issues the first AP. The old
coordinator never runs. The resulting directory uses the
[standalone management commands](../../docs/operations.md#transferred-pan).
Use `--importer /usr/local/bin/fabric-coordinator` for subsequent AP
issuance and registry changes. Preserve the entire state directory.
If installation stops midway, inspect the files before recovery.

Both services opt into [general ZCL](../zigbee2mqtt/README.md#general-zcl-commands).
The client uses adapter `fabric` with a separate data directory. The web
frontend is off. Keep admission closed until the AP has a working link.

Add `--ha` at initialization to enable Home Assistant discovery with
Zigbee2MQTT defaults. Allow discovery publication under `homeassistant/`
and subscription to `homeassistant/status` on the existing broker. Home
Assistant uses its own credentials and must have access to the selected
state and command topics. Discovery is off by default.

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

### Optional read-only panel

The package includes a standalone lab viewer. To try it on Debian, prepare
[panel.json](../../docs/quick-start.md#4-start-the-local-panel) in
`/etc/zigbee-fabric/` as root with mode 0600 and a separate read-only MQTT
account. Run the following transient unit after the observer starts.
The observer account can read the panel's separate subscription
credentials. Keep Zigbee2MQTT's data directory private.

```sh
install -d -m 0750 -o root -g ziggurat-observer /etc/ziggurat-panel
install -m 0640 -o root -g ziggurat-observer /etc/zigbee-fabric/panel.json /etc/ziggurat-panel/panel.json
systemd-run --unit=fabric-panel --collect \
  -p User=ziggurat-observer -p Group=ziggurat-observer \
  -p WorkingDirectory=/var/lib/ziggurat-observer \
  -p ProtectSystem=strict -p NoNewPrivileges=yes \
  /opt/zigbee-fabric/bin/node --max-old-space-size=128 \
  /opt/zigbee-fabric/build/zigbee2mqtt/panel.cjs /etc/ziggurat-panel/panel.json
```

Use `http://127.0.0.1:8787/` locally or over SSH forwarding. The listener
trusts local users. Stop it with `systemctl stop fabric-panel` before
switching packages. Start it again after an upgrade or reboot.

### Observer diagnostics

Use `route_change` for a router's next hop and `parent_change` for
a child's parent. Short transitions between surveys can go unseen.
As root, compare the [AP registry](../../docs/operations.md#ap-registry)
with the running coordinator under the fabric account.

```sh
base=/opt/zigbee-fabric
runuser -u ziggurat -- env PATH="$base/bin:/usr/bin:/bin" \
  python3 -IB "$base/bin/ap-registry.py" --fabric /var/lib/ziggurat \
  check --importer /usr/local/bin/fabric-coordinator --client "$base/build/zigbee2mqtt"
```

Omit `--importer` for the legacy package. The packaged `bin/latency.py`
reads Zigbee2MQTT journal lines from standard input (`journalctl -o cat`).
It counts failed Time replies separately from configuration and set
errors. The `time_reply_aps_timeouts`, `time_reply_client_timeouts`
and `time_reply_other_errors` fields appear only when observed.
For failed MQTT GETs, `get_errors` counts all failures. The counters
`get_client_timeouts`, `get_aps_timeouts` and `get_reply_timeouts`
distinguish a missing delivery verdict, an explicit APS timeout and a
missing ZCL reply. The overlapping `get_errors_with_reply` count requires
the adapter's `zcl=matched` marker, which older logs lack.
Only the restricted pilot relay policy emits command timings.
The same `bin/ap-registry.py` supports an encrypted
[cold coordinator backup](../../docs/operations.md#cold-coordinator-backup)
with OpenSSL 3 while the services are stopped.

## Upgrade

Use the installer from the new, verified package as root. Keep that
directory available for recovery. Use the original coordinator EUI in
place of the example below.

```sh
sh install.sh update 0200000000000001
```

The first update from a pre-journal installation takes the existing
root-owned release as its baseline. Verify its origin first. Updates
require the same coordinator variant and matching Zigbee2MQTT and
zigbee-herdsman versions. Changing those requires a separate migration
review because the client can rewrite its database on startup.

The installer stages the release before stopping services and records
the switch in `/etc/zigbee-fabric/releases.json`. It temporarily disables
the three units, validates the current AP registry with the selected
release, replaces the code link and templates, and starts the services.
It checks each unit three seconds after startup and restores autostart.
A failed activation triggers one attempt to restore the last committed
release. The command reports failure even if that attempt succeeds.

## Rollback and interrupted updates

Choose the command that matches the situation. Run it from the same
verified installer directory. Neither command needs the previous archive.

| Situation | Command |
| --- | --- |
| The update completed but the new release has a problem | `sh install.sh rollback 0200000000000001` |
| A switch was interrupted or the installer reports a pending switch | `sh install.sh recover 0200000000000001` |

Rollback selects the previous installed release. It consumes that
rollback point on success, so repeating the command cannot reapply a
bad update. Use `update` with a verified package to install it again.
Recovery returns to the last committed release. After an interruption
services may stay disabled across a reboot until you run `recover`.
If there is no pending switch, inspect service status before retrying.

Keep the release directories, journal and data intact. If verification
fails, stop and investigate the mismatch. Never edit the journal, restore
old counters, or use `init` to repair an existing PAN. See the
[recovery rules](../../docs/operations.md#restart-and-upgrade).

```sh
systemctl status ziggurat@0200000000000001 ziggurat-z2m@0200000000000001 \
  ziggurat-observer@0200000000000001
```

The [standalone coordinator](fabric-coordinator@.service) runs as
`ziggurat@<eui>` and signals readiness after loading
state, reserving counters and binding the API. Check the [client](ziggurat-z2m@.service)
logs, MQTT bridge identity, admission status and an actual device read.
A running process alone cannot confirm MQTT or radio delivery.
See [guest checks and remaining limits](../../docs/evidence/install.md#interrupted-update-and-rollback).
