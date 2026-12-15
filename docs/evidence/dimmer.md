# Reporting and client shutdown

2026-12-14, base `47e237d` plus the adapter and converter changes.

## Physical devices

On the [two-AP pilot](stability.md), the YSRSAI ZB-DL01 acknowledged
delivery but never sent the expected Configure Reporting Response.
With Default Responses enabled, endpoint 1 on profile 0x0104 returned
`06 82` and `08 82` in Default Responses (command 0x0b) to Configure
Reporting and Read Reporting Configuration on both OnOff and Level.
Status 0x82 means unsupported general command. Attribute 0 reads returned
`00 00 00 10 00` and `00 00 00 20 fe` respectively. A separate read on
profile 0xc05e timed out.

The [staged converter](../../integrations/zigbee2mqtt/stage.cjs) handles
only this manufacturer, model, endpoint and these two attributes under
the restricted policies. It requires the matching negative response and
a successful, in-range read. It records no reporting agreement. Timeouts
and other failures propagate. At 15:42:33 UTC automatic setup logged
`reporting unsupported (0x82), verified by read` twice and succeeded.
A second MQTT configure request at 15:42:42 returned OK in 950 ms.
Use explicit reads for verification. Unsolicited reports remain unproven.

## Reading a timeout

[YSRSAI ZB-DL01](https://unpkg.com/zigbee-herdsman-converters@26.125.0/dist/devices/ysrsai.js)
uses `tuyaLight` with reporting enabled. In
[herdsman 11.2.0](https://unpkg.com/zigbee-herdsman@11.2.0/dist/zspec/zcl/definition/foundation.js),
`configReport` (0x06) requires `configReportRsp` (0x07) even with
`disableDefaultResponse` set. Both sources inspected 2026-12-14.

An old `Ziggurat reply timeout` alone cannot establish delivery. On the
next timeout, check the [adapter](../../integrations/zigbee2mqtt/ziggurat.cjs)
fields together.

- `delivery=pending` means the send transaction was incomplete at timeout.
  `confirmed` means the server replied and both send confirmations arrived.
  The device may still have failed to configure reporting.
- Compare `expected` with `observed`, the last header from that source
  address and cluster during the wait. An unrelated report can replace it.
  `none` means no such header reached the matcher. A mismatched sequence,
  reversed direction or successful Default Response cannot complete the
  request. No payload or automatic retry was added.

## Metering and shutdown

The [TS011F_plug_1_1 converter](https://unpkg.com/zigbee-herdsman-converters@26.125.0/dist/devices/tuya.js)
and [reporting defaults](https://unpkg.com/zigbee-herdsman-converters@26.125.0/dist/lib/reporting.js)
were inspected 2026-12-14. For Zbeacon TS011F endpoint 1 the pilot allows
electrical and metering binds to coordinator endpoint 1, delivered energy,
RMS voltage and RMS current reporting and four voltage and power scale
reads. The converter skips active power reporting for Zbeacon.
After earlier policy refusals, the physical Zbeacon returned MQTT
configuration success at 15:38:01 UTC. Its database showed all three
reporting records. This does not establish measurement accuracy.

Previously, normal stop terminated the socket without a Close frame,
consistent with the server warning about a missing closing handshake.
The test peer received Close 1000 after admission closed. A silent peer
has one second to close before forced termination.

## Reproduction

Darwin arm64, Node 24.13.0, Zigbee2MQTT 2.14.3, ws 8.22.0.
From the repository root with a prepared npm cache run

```sh
sh tools/test-client.sh >build/stability-client.log 2>&1
```

34 client and 5 frontend tests passed. The [adapter tests](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
use synthetic replies and a simulated device registry. For the physical
run the operator retained private probe scripts and checked the endpoint,
transaction number, command, attribute, type and status before logging success.

## Missing OnOff readback

**Physical pilot, 2026-12-15 UTC.** The ZB-DL01 confirmed On at
20:41:24.741. The next set failed at 20:41:35.354 while waiting for
an OnOff read. The observer saw a cluster 6 frame at 20:41:25.151
but stored no command or sequence number. Neither delivery of that
read nor the point of loss is known. Three independent reads later
returned Off in 182, 116 and 118 ms. During the same click sequence,
the two-channel switch spent 1193 and 1723 ms in the per-device queue.
Total times to verified state were 4310 and 4875 ms. These measurements
include readback and do not time the physical relays.

**Adapter change and simulation.** The [pilot adapter](../../integrations/zigbee2mqtt/ziggurat.cjs)
now records the same header diagnostics for OnOff reads as for reporting.
For a router's first verification read, a confirmed send with no matching
response at 3 s allows one fresh read with a 7 s timeout. Queueing adds
time. Pending sends and end devices retain the original deadline.
Commands are never repeated. A recovered operation logs `read_retry=1`.

From the repository root on Darwin arm64, Node 24.13.0, with the pinned
packages cached, `npm_config_offline=true sh tools/test-client.sh`
passed 36 client and five frontend tests. The [frontend fixture](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
dropped the first response and observed one Off and two reads with
different transaction numbers. [Adapter tests](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
covered stale responses, pending delivery and end devices.

**Deployment.** At 20:48:14 only the test Zigbee2MQTT client restarted.
Six MQTT reads returned fresh states in 146 and 309 ms (plugs), 595 and
682 ms (two channels), 208 ms (single switch) and 219 ms (LED). No relay
was switched by these checks. The retry path was exercised in simulation
only. The radio path of the original timeout remains unknown.

## Two-channel queue

**Source and simulation, 2026-12-15.** In Fabric `66dd0f6`,
[Herdsman 11.2.0 Queue](https://unpkg.com/zigbee-herdsman@11.2.0/dist/utils/queue.js)
serialized jobs with the same network address until both delivery and
the requested reply completed. The [adapter](../../integrations/zigbee2mqtt/ziggurat.cjs)
now keys pilot OnOff work by network address and endpoint. Each relay
keeps its order. The global four-job limit and the lighting profile's
device-wide ordering are unchanged.

From the root on Darwin arm64 with Node 24.13.0 and the pinned cache,
`npm_config_offline=true sh tools/test-client.sh` passed 37 client and
five frontend tests. The [regression test](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
holds the first endpoint's response while the second replies with the
same transaction number. A queued On and read stay behind the first Off.

**Physical reads, 2026-12-15 UTC.** On the Linux pilot (Node 24.24.0,
Zigbee2MQTT 2.14.3), subscribe to the two-channel QBKG39LM's state and
publish two consecutive non-retained MQTT `/get` requests with
`{"state_left":""}` and `{"state_right":""}`. Measure until the second
distinct fresh `last_seen`. Cross-check one inbound cluster 6 frame
per endpoint in the observer. Wait about 790 ms between pairs.

| Client | Six pairs in order (ms) | Median (ms) |
| --- | --- | ---: |
| 20:54:25, per device | 1720, 967, 966, 926, 967, 938 | 966.5 |
| 20:54:51, per endpoint | 1301, 532, 611, 626, 624, 344 | 617.5 |

Only Zigbee2MQTT restarted between runs. All 24 responses arrived.
This small sample measures paired reads. It does not measure actuation
or change how often a sleepy end device polls its parent.
