# Zigbee2MQTT managed adapter

Ziggurat owns the PAN, Trust Center and network security state. Herdsman
attaches over a trusted loopback WebSocket and keeps its own interview
database. See the [controller contract](../../docs/adr/0007-managed-zigbee2mqtt.md).

The [current lockfile](package-lock.json) pairs Zigbee2MQTT 2.14.4 with
zigbee-herdsman 11.3.0 and converters 26.139.0. Keep the adapter and
Zigbee2MQTT on one Herdsman installation. Review the staged files and
[response matching](../../docs/evidence/clients.md#december-26-dependency-upgrade)
before changing these pins.

## Local replay

Run `sh tools/test-client.sh` from the repository root. It stages the
[adapter](ziggurat.cjs) and [pinned dependency patches](stage.cjs)
in `build/zigbee2mqtt/`. The [tests](tests/) use synthetic configuration,
a loopback coordinator and a temporary Aedes MQTT broker. See the
[prerequisites](../../tools/README.md).

The [model checks](tests/models.test.cjs) exercise 18 converter definitions,
including multi-channel switches, valves and sensors. See the
[coverage and limits](../../docs/evidence/clients.md#alpha-model-compatibility)
before making device support claims.

The [crash tests](../../docs/evidence/clients.md#fresh-database-and-crash-recovery)
cover an interrupted OnOff command and a coordinator restart while the
bridge is online. On disconnect, Zigbee2MQTT exits. Its supervisor must
restart it with the existing interview database and pinned PAN identity.
Verify an uncertain command with a fresh read before considering a retry.
After staging the client, run `sh tools/test-compat.sh` from the root for
the [simulated plug interview, control, report and client recovery](../../docs/evidence/clients.md#managed-plug-and-client-recovery).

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

### Replacing an existing Zigbee2MQTT instance

For a single cutover, preserve the old MQTT base topic and HA discovery
settings. Before stopping the old instance, record IEEE addresses, exact
`friendly_name` values, HA overrides and the current HA entity IDs and
areas. Keep this inventory private. Preload the names and reviewed
overrides by IEEE address in the new instance. Check for name collisions
with existing Fabric devices. Leave the HA registry intact.

Check the retained discovery payloads for `availability` before cutover.
When `availability_mode` is `all` and the payload lists both
`<base>/bridge/state` and `<base>/<friendly_name>/availability`, preserve
the old global and per-device availability settings. A successful state
read can coexist with a retained offline status. Verify both topics after
[restarting the client](../../docs/evidence/clients.md#december-26-mqtt-cutover).

Stop the old publisher before reusing its topic. Keep HA discovery off
on the new instance during pairing. Compare the interviewed devices and
their exposed properties with the inventory before enabling discovery.
Then check HA entity IDs, area assignments and automations, especially
for multiple endpoints or changes in converter definitions.

Source review on 2026-12-26 of [Zigbee2MQTT 2.14.4](https://registry.npmjs.org/zigbee2mqtt/2.14.4),
`dist/extension/homeassistant.js`. For devices, `getDevicePayload` uses
the IEEE address in the device identifier. `discover` builds the default
entity ID from the name but builds the unique ID from the IEEE address,
object ID and base topic. During startup, `onMQTTMessage` can clear
retained discovery entries for missing devices using the same base topic.
A configured name alone cannot prevent that cleanup. Preservation of HA
registry entries across a physical cutover remains unverified.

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
detection. A registered AP is not evidence of RF connectivity.
The observer logs router `route_change` events for distinct known next
hops in consecutive valid route tables with stable membership. A
missing neighbor table does not suppress this comparison. A gap in
route data breaks the comparison.

In new journals, `frame.kind` classifies ZCL headers without storing
attribute values. A `snapshot` marks neighbor coverage with `complete`
and the route separately with `routeStatus` (`active`, `no_active_route`,
`unknown_hop` or `unavailable`). Missing fields in older records mean
unknown. Neither table proves [which AP forwarded a frame](../../docs/adr/0012-fabric-panel.md#verification).

The `neighbor_coverage` event gives the expected and received table
counts, missing sources and overall completeness. Within a stable
survey, each router has `neighborStatus` of `reported` or `unavailable`.
For a child, `observedParent` and status `observed` identify one parent
even during a partial survey. Multiple reports are `ambiguous`. An
unseen child stays `unknown` until a complete survey can establish
`missing`. Only complete surveys populate `parent` and support
`parent_change` or `child_missing`. The latter requires two misses.

### Neighbor table retries

Every five minutes the observer reads neighbor tables from the coordinator,
APs and routers. Only an AP or router Mgmt_Lqi timeout schedules a second
attempt. Other tables can run during the ten-second wait. The retry starts
from page zero at the next table boundary after the wait, subject to a
fresh inventory and address check. The observer skips retries for
malformed neighbor replies, ZDO errors and local neighbor reads.
End devices receive no direct probes. Zigbee2MQTT availability
remains independent.

The local coordinator builds each Mgmt_Rtg page from the current
routes. On a failed read, the observer discards all pages, logs
`routes_retry` with the reason and restarts once from page zero after
100 ms if identities remain stable. This adds no radio traffic.
`routes_read` records successful pagination and `routes_unavailable`
records final failure. Check `snapshot.routeStatus` for usability after
the inventory check. Equal page totals cannot detect every concurrent
change.

The journal records `table_first_failure` immediately. A `table` with
`attempt: 2` denotes recovery. `table_unavailable` denotes a final failure.
`table_stats` counts first attempts (including the coordinator), first
failures, first timeouts, retries and recoveries for the neighbor pass.
A recovered table can contribute to a complete survey. Older records do
not distinguish attempts.

### WindFront network map

In **Network**, choose **Raw** and **Map**. To collect active routes,
enable routes before loading the scan. This makes extra read-only
Mgmt_Rtg requests to the coordinator, routers and registered APs.
Allow time for missing devices to time out. Changing the view,
destination or filters reuses the same scan without polling devices.

After updating the managed client, reload the entire browser page once.
The page selects the map module by its content hash. **Reload** inside
the map requests fresh Zigbee tables and keeps the loaded module.
Look for **AP → Router LQI** in the **Neighbors** legend.

- **Neighbors** shows cyan APs with the configured `ZIGGURAT_AP_NAMES`
  labels or short addresses. Cyan Ethernet lines show inventory membership.
  They carry no LQI. Each AP → router arrow uses the LQI reported by
  that router, like its device card. The AP's reverse row can contain
  a synthetic 255 and stays in raw data only. A direct end-device child
  still uses the parent's report. Minimum LQI applies per direction
  before WindFront combines peer readings. Zero keeps measured zeros.
  WindFront still selects a subset of ordinary router sibling links.
- **Active routes** draws orange arrows from a reporting node to its
  next hop. The number counts destinations that share this hop.
  Select a destination to see just its entries. Missing tables, direct
  children, source routing and unknown addresses can leave gaps.
  Each table was read at a different time. A complete-looking chain
  cannot prove which AP carried a particular packet. A device that
  replies with ZDO NOT_SUPPORTED (0x84) counts separately from a
  failed table. This response ends that read without a retry.
- Grey nodes have explicit offline availability. An unanswered table
  alone leaves availability unchanged. **Hide stale & offline links**
  suppresses their links and hides sampled edges 330 seconds after scan
  start. Reload to collect new tables. A new observer sweep does not
  refresh this map. Ethernet membership remains visible in Neighbors.
  With the filter off, stale or offline neighbor links appear grey
  with a stale label.

The managed raw response adds `fabric.started` (Unix milliseconds),
`fabric.aps` (IEEE to display name) and optional `fabric.routes`
(IEEE triples of reporter, next hop and destination). With routes
enabled, `fabric.unsupported` lists explicit 0x84 responders. Existing raw
links, Graphviz and PlantUML retain their formats. The staging script
embeds [the map helpers](fabric-map.cjs) and reuses the
[observer's table validation](observer/observe.cjs). Keep both files
with `stage.cjs` when staging a private install.

### Reading LQI in WindFront

The staged Home and device cards use complete Mgmt_Lqi tables already
received during observer sweeps or map scans. After startup, wait for
the next sweep. A partial read keeps the previous complete table.
After 330 seconds a sample displays as **Stale** with its original time
on hover. It stays visible for one extra five-minute cycle. Its numeric
`linkquality` is null, excluding it from Low LQI. After 630 seconds the
card shows a dash. A new complete table replaces the old one immediately,
even if empty. Fresh parent reports take precedence over old ones.
The client checks for changes every three seconds while a browser is
connected. A dash means no usable measurement. Zero is a measured value.

- **Router** — Each label shows how the router hears that AP. The
  numeric `linkquality` field takes the highest available direct value.
  With more than two APs the badge shows the best value and lists the
  others on hover. Optional `ZIGGURAT_AP_NAMES` maps lowercase IEEE
  strings to short labels in a JSON object. Defaults use short addresses.
- **Mesh** — The router lists another known router but no direct AP.
  The badge shows its strongest known peer measurement. Hover for the
  peer name and table time. The direct numeric field stays null.
- **End device** — A single parent reporting this child supplies its
  LQI. Hover for the parent and sample time. Ambiguous reports give a dash.

WebSocket `fabric_lqi` includes table timestamps and both directions
for routers. `at_device` is AP → router. `at_ap` is the AP table entry
for the router and can contain [synthetic values](../../docs/evidence/stability.md#december-25-bidirectional-lqi).
Table time records collection, not the age of the last packet. These
values cannot establish the active route or delivery success. The overlay
leaves MQTT publications, persisted state and `last_seen` unchanged.
WindFront excludes the overlay from Recent activity and Activity while
retaining any device changes reported in the same update. Ordinary
sources without `fabric_lqi` keep their original activity behavior.
Force a page reload after updating the staged assets under the same names.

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

## General ZCL commands

Use the staged `fabric` adapter with the [standalone coordinator](../../coordinator/).
Set `ZIGGURAT_ZCL=1` in **both** the coordinator service and Zigbee2MQTT.
Leave `ZIGGURAT_PILOT`, `ZIGGURAT_LIGHTING`, `ZIGGURAT_TEST_WRITES` and
`ZIGGURAT_BENCH_TARGETS` unset. Pin `ZIGGURAT_EXPECTED_IEEE`, PAN ID,
extended PAN ID and one matching channel (11–26). Keep the observer
separate. The original pilot and lighting modes still expect channel 25.

The client requests `X-Fabric-ZCL: 1` during WebSocket upgrade. An older
or disabled host cannot acknowledge the capability, so startup stops
before any device command. The header negotiates features. Any process
with access to the privileged loopback socket must already be trusted.
Restrict MQTT writes, including bridge requests and custom converters.

Herdsman encodes the command and the adapter forwards the frame without
a device, cluster or command list. Zigbee2MQTT's converter for each
device determines the available properties, values and payloads.

| Operation | Behavior |
| --- | --- |
| Device commands | Global and cluster-specific ZCL frames in either direction, including manufacturer codes, attribute writes, reporting and command responses. Application endpoints 1–240 and nonzero profiles. The coordinator advertises HA endpoint 1. |
| Replies | Match address, endpoints, profile, cluster, direction, transaction, manufacturer and response command. Require APS confirmation for ZCL unicast. A command error or delivery failure rejects the request. |
| Groups and broadcasts | Group IDs 1–65527. Broadcast targets 0xfffb, 0xfffc, 0xfffd or 0xffff, including destination endpoint 255. Wait for the stack's final send result. Verify member state separately. |
| Device management | Discovery, table reads, bind/unbind to a device or group, address lookup and individual leave. Use **All** for admission through routers for up to 60 seconds. |

The caller's timeout still applies to the ZCL reply. If that reply
matched in time, the send was accepted and handoff succeeded, the
adapter can wait up to 15 s from handoff for the APS verdict alone.
A longer caller timeout still applies. The adapter does not resend
the command during this wait.

In a delivery error, `zcl=matched` means the expected response arrived
before the error. A client timeout lists the outstanding stages in
`missing=`. For example, `missing=aps` means the client received no
APS verdict. Command 18 status 7 means the stack explicitly reported
an [APS ACK timeout](../../docs/evidence/clients.md#delivery-after-a-zcl-reply).
Both fail the request.

Optimistic publishes are disabled. Use a report or a fresh read to
verify the result. Check state before repeating a relative command or
toggle. Frame size remains subject to the driver's APS/NWK limits.
This mode adds no fragmentation, Green Power, Inter-PAN/Touchlink,
install-code enrollment, channel migration, key management or coordinator
restore. [Simulated coverage](../../docs/evidence/clients.md#general-zcl-transport)
does not establish compatibility with every physical model.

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
