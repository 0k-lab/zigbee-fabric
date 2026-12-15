# Zigbee2MQTT managed adapter

Ziggurat owns the PAN, Trust Center and network security state. Herdsman
attaches over a trusted loopback WebSocket and keeps its own interview
database. See the [controller contract](../../docs/adr/0007-managed-zigbee2mqtt.md).

## Local replay

Run `sh tools/test-client.sh` from the repository root. It stages the
[adapter](ziggurat.cjs) and [pinned dependency patches](stage.cjs)
in `build/zigbee2mqtt/`. The [tests](tests/) use synthetic configuration,
a loopback coordinator and a temporary Aedes MQTT broker. See the
[prerequisites](../../tools/README.md).

## Home Assistant deployment options

The [target](../../docs/adr/0007-managed-zigbee2mqtt.md) is a standalone
coordinator with a protected endpoint. Keep the user's stock Zigbee2MQTT
app and broker in Home Assistant OS, or run them independently elsewhere.
An optional HA app could run just the coordinator. A ZHA client would
connect directly without MQTT. [Neither stock client](../../docs/evidence/clients.md)
can attach to the managed pilot today.

For Zigbee2MQTT, use the existing Mosquitto broker when HA already has one.
The [MQTT integration](https://github.com/home-assistant/core/blob/2026.12.0/homeassistant/components/mqtt/manifest.json)
declares `single_config_entry` in Core 2026.12.0. The [lab installer](../systemd/README.md)
bundles the patched client and installs Mosquitto on the guest.

An existing Zigbee2MQTT instance may keep its own coordinator and PAN.
Give Fabric a distinct [MQTT base topic](https://www.zigbee2mqtt.io/guide/configuration/mqtt.html)
and match HA's [discovery prefix and status topic](https://www.zigbee2mqtt.io/guide/configuration/homeassistant.html).
Keep one client per coordinator.
Source and configuration review on 2026-12-14 at `dff4dad`.

## Managed AP inventory

The [Linux coordinator](../../docs/adr/0009-coordinator-placement.md)
owns the AP registry. Request `0x7d` has an empty body. Success carries
version 1 and zero or more little-endian pairs of a 16-bit unicast
address and a 64-bit EUI. Malformed or duplicate entries invalidate
the entire response. The mixed coordinator learns its single AP from
authenticated ZLS2 traffic. The inventory stays empty until that AP sends
a valid frame. Pilot control and observation require inventory support.
The retired Slot 2 server predates this command.

Pilot mode refreshes the inventory at startup, every 30 seconds and
around map scans. The [observer](observer/observe.cjs) tracks each
reporting AP separately and discards a sweep if membership changes
between its two checks. Changes within a polling interval can escape
detection. A registered AP is not evidence of RF connectivity. The map
shows a router's LQI only when one AP reports it unambiguously.
The observer logs router `route_change` events for distinct known next
hops in consecutive complete samples with stable membership. These
events are independent of child `parent_change` events.

In new journals, `frame.kind` classifies ZCL headers without storing
attribute values. A `snapshot` marks neighbor coverage with `complete`
and the route separately with `routeStatus` (`active`, `no_active_route`,
`unknown_hop` or `unavailable`). Missing fields in older records mean
unknown. Neither table proves [which AP forwarded a frame](../../docs/adr/0012-fabric-panel.md#verification).

## Packet ingress

Attach the observer before starting the adapter. A `start` event with
`ingress: true` means the standalone host accepted the optional
[subscription](../../docs/evidence/ingress.md). Each `ingress` row
names the forwarding AP as `point` and records the host time, NWK
sequence and packet kind. A clear ZCL header may identify a report or
reply. Encrypted APS data stays classified as `aps`. No values are logged.

`matchedBy` describes the device match. An IEEE match also checks the
short address. A short address alone (`nwk`) may be stale after reuse.
Unknown or conflicting sources keep a null device ID. Count delivered
ZCL events with `frame`. Counting `ingress` includes retries and control
traffic. Older journals cannot recover this information.

## Access and state

In the staged client, select `fabric` and a trusted loopback WebSocket.
The pilot alias `ziggurat` uses the same implementation. Neither name
is available in [stock Zigbee2MQTT](../../docs/evidence/clients.md). Check the
expected coordinator EUI, PAN, extended PAN and channel before attaching.
The zero key placeholder satisfies the configuration schema. Never put
the real network key in this client. It cannot restore coordinator state.

The adapter defaults to read-only. The restricted pilot policy supports
bounded admission, scoped reporting and verified commands. Confine test
write policies to simulations and protect the raw socket.
Private deployments, the hub launcher and viewer live with site operations.

## Lighting on the Linux coordinator

For an isolated [Path 1](../../docs/operations.md) PAN, set
`ZIGGURAT_EXPECTED_IEEE` to the coordinator EUI and `ZIGGURAT_LIGHTING=1`
in the Zigbee2MQTT process. Keep pilot and test-write flags unset.
Remove any retired `ZIGGURAT_BENCH_TARGETS` setting before startup.
Startup requires the `POSIX-fabric` platform marker and AP inventory.
The marker checks compatibility. The loopback socket still requires
trusted local clients. The mixed pilot retains its existing policy.

- Select **All** for router-only admission, limited to 60 seconds.
- Use individual or group On/Off, absolute brightness, XY, hue with
  saturation and color temperature. Toggle is individual only.
- Add or remove one group membership at a time. Bind and unbind OnOff,
  Level and Color to coordinator endpoint 1. Reporting is limited to the
  pinned converter settings for OnOff, Level, color temperature and XY,
  plus [Zbeacon measurements](../../docs/evidence/dimmer.md#metering-and-shutdown).
  The YSRSAI ZB-DL01 can reject reporting and still pass a verified read.
- A group send waits for the coordinator's broadcast verdict. It cannot
  confirm individual delivery. Optimistic state updates are off. Check
  reports or read the device with `/get` before retrying.

On 2026-12-14, `sh tools/test-client.sh` on Darwin 27.2 arm64, Node
24.13.0, exercised Zigbee2MQTT 2.14.3 and herdsman 11.2.0 over loopback.
The [5110.40 fixture](tests/frontend.test.cjs) tested setup, individual
brightness, XY and temperature readback, group membership and group
brightness. [Adapter tests](tests/adapter.test.cjs) cover negative
verdicts and policy boundaries. No physical lamp participated.
