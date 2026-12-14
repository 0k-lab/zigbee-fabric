# Start the Linux coordinator at boot

Use one [service instance](ziggurat@.service) on a dedicated Linux host
or an auto-starting systemd guest. Keep the privileged WebSocket on
loopback. Restrict UDP 19790 to the AP network. No radio is required.

## Install on a fresh lab host

Use a dedicated, unprivileged `ziggurat` user and group. Follow the
[test PAN instructions](../../docs/operations.md) to prepare a new
private directory on durable local storage. Install that directory at
`/var/lib/ziggurat` before first use, owned by `ziggurat:ziggurat`
(0700 directories, 0600 files). Never copy running or archived PAN state.

From the repository root build for the guest architecture, then install
as root on that guest. Set `EUI` to the original 16 lowercase hex digits
from provisioning.

```sh
cargo build --locked --release -p ziggurat-server --bin ziggurat
install -m 0755 target/release/ziggurat /usr/local/bin/ziggurat
install -m 0644 integrations/systemd/ziggurat@.service /etc/systemd/system/
unit="ziggurat@${EUI:?Set the coordinator EUI}.service"
systemd-analyze verify /etc/systemd/system/ziggurat@.service
systemctl daemon-reload
systemctl enable --now "$unit"
systemctl status "$unit"
```

The [server](../../crates/ziggurat-server/src/main.rs) signals
[`READY=1`](https://www.freedesktop.org/software/systemd/man/latest/sd_notify.html)
after state validation, exclusive locking, counter reservation and API bind.
APs can come online later. Check actual reachability with a device read.

On failure systemd waits 15 seconds before retrying, with three starts
allowed in five minutes. Inspect `journalctl -u "$unit" -b` privately.
Preserve every state file. Resolve mount, permissions, ownership or port
conflicts before `systemctl reset-failed "$unit"` and `systemctl start "$unit"`.
For inconsistent counters or suspected rollback, stop and follow
[recovery limits](../../docs/operations.md#restart-and-upgrade).

On Linux, run `cargo test --locked -p ziggurat-server --bin ziggurat
fabric::manager_receives_readiness` to check local notification delivery.

## Optional Zigbee2MQTT in the same guest

Use a separate unprivileged `zigbee2mqtt` account, Node 24 at
`/usr/bin/node` and a local, authenticated Mosquitto broker. Stage the
[pinned client](../zigbee2mqtt/README.md#local-replay) in a fresh checkout
and install its tested `build/zigbee2mqtt` tree read-only to the service
at `/opt/zigbee-fabric/build/zigbee2mqtt`. Keep writable data in a new
0700 `/var/lib/zigbee2mqtt` owned by the client. Deny it access to
`/var/lib/ziggurat`.

Prepare a private `configuration.yaml` in the data directory using the
[working example](../zigbee2mqtt/tests/mqtt.test.cjs). Pin the new PAN ID,
extended PAN ID in little-endian byte order and channel 25. Use the zero
key placeholder, adapter `ziggurat`, port `ws://127.0.0.1:9999` and a
dedicated MQTT topic and credentials. Leave the frontend off until secured.

```sh
install -m 0644 integrations/systemd/ziggurat-z2m@.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now "ziggurat-z2m@${EUI:?}.service"
```

The [client unit](ziggurat-z2m@.service) waits for coordinator startup
and retries on disconnect. Verify the MQTT bridge identity and closed
join window after reboot. This enables the [lighting policy](../zigbee2mqtt/README.md#lighting-on-the-linux-coordinator)
only on the new fabric.
