# ADR 0012 — Fabric Panel observations

**Proposed, 2026-12-15.** Start with a read-only, local view of one
[Linux-owned PAN](0009-coordinator-placement.md). Keep device controls
and automations in [Zigbee2MQTT or Home Assistant](0007-managed-zigbee2mqtt.md).
The panel can disappear without affecting routing, admission or monitoring.
This is an API design and [observer trial](#verification). No HTTP service
or control surface ships with it.

## Operator decisions

| View | First question | Evidence and next step |
| --- | --- | --- |
| Overview | Can I trust this view? | Show coordinator, observer and client independently. Show last successful sample, gaps and planned maintenance. An old observer heartbeat makes dependent readings stale. |
| APs | Is one area affected? | List each enrolled AP, its last authenticated exchange and last successful table read separately. Show recently associated devices as potentially affected. Check the other APs before concluding a wider outage. |
| Device | Which point handled my sensor? | Show last frame and last attribute report separately. Beside them show the observed parent, neighboring radios with LQI and the coordinator's next hop, each timestamped. Only a correlated ingress observation can name the receiving AP. |
| Timeline | What changed during the last day? | Filter by AP, device and event. Show gaps, joins, leaves, parent and route changes separately. Keep command queue time, delivery and state verification distinct. Mark an unconfirmed command as unresolved. |
| Setup | Can this AP join? | Show [enrollment](0011-ap-enrollment.md) phase, transaction, expiry and reason for a blocked step. A discovered candidate is outside the trusted inventory. A revoked identity stays retired. |
| Maintenance | Can I restart, replace or restore? | Show component versions, startup blocks, independent NWK and APS limits, key update progress and latest backup verification time. Missing proof of freshness blocks recovery. Revocation cannot erase credentials on a lost AP. |

## Proposed local API

All paths below use authenticated `GET` under `/v1`. Read from a bounded
snapshot of existing telemetry. Opening or refreshing the panel must
never send Zigbee probes, start a scan or open joining. Use opaque IDs
stable across address changes. Bind cursors to the caller, filters and
snapshot revision. Reject stale cursors with 409 and request a fresh
snapshot. Use 401 for missing authentication and 403 for missing access.

| Resource | Result |
| --- | --- |
| `/overview` | Collection time, revision, observation window, component health and survey coverage |
| `/aps`, `/aps/{id}` | Paginated inventory, lifecycle, version, last authenticated RX and TX, table time, transport errors and associated device IDs |
| `/devices`, `/devices/{id}` | Paginated inventory, role, last frame, last report, parent, radio links and outbound route |
| `/events?since=…&until=…&device=…&ap=…&kind=…&cursor=…` | UTC interval, newest first, unique event IDs, source, subject and next cursor. Return actual coverage when retention truncates the interval. |
| `/maintenance` | Reservation limits, participating peers, pending key phase, missing confirmations and backup age, verification result and recovery blockers |

For each observation return a value, UTC observation time, source and
status. Use `unknown` for missing or ambiguous evidence, `unavailable`
for an explicit failed query and `stale` for expired evidence. Retain
the last good timestamp separately. In the current five-minute survey,
a heartbeat older than 330 s is stale. Track ages independently for
other sources. A sleeping device needs its own expected interval.

For example, two different APs may appear in a single device record.

```json
{
  "id": "sensor-a",
  "lastFrame": {"kind": "report", "at": "2026-12-15T20:00:10Z", "source": "zcl", "status": "observed"},
  "ingressAp": {"value": null, "at": null, "source": "transport", "status": "unknown"},
  "parent": {"value": "ap-a", "at": "2026-12-15T20:02:24Z", "source": "neighbors", "status": "observed"},
  "nextHop": {"value": "ap-b", "at": "2026-12-15T20:02:24Z", "source": "routes", "status": "observed"}
}
```

A table sampled after that frame cannot reconstruct its path. For
`no_active_route` and `unknown_hop`, show an unknown next hop with the
specific reason. A failed route query can coexist with a known parent.
Keep the last sampled route separate from any actual command trace.

Use a read-only identity and a strict field allowlist. Keep the privileged
coordinator socket, full addresses, raw payloads, credentials, pairing
secrets, backup files and key material out of the API and logs. Setup and
maintenance actions require separate authenticated workflows and a fresh
revision check. This design grants no write capability.

## Verification

**Existing pilot evidence.** The [archived day](../evidence/stability.md#rolling-day-ending-2026-12-15-151945-utc)
contained 1,779 frames and two parent changes with no leaves. It lacked
frame classifications. Leave the report count and individual ingress
APs unknown. The [LED timeout](../evidence/dimmer.md#missing-onoff-readback)
also shows why a ZCL frame alone cannot confirm state.

**Host simulation.** From the repository root on Darwin arm64 with
Node 24.13.0 and the pinned cache, run
`npm_config_offline=true sh tools/test-client.sh`. On 2026-12-15,
base `3fbb165` plus these changes, 40 client and five frontend tests
passed. The [observer cases](../../integrations/zigbee2mqtt/tests/observe.test.cjs)
cover ambiguous parents, stale address reuse, inventory changes mid-scan,
failed versus empty route tables and frame classification without payloads.
A heartbeat gap or rejoin interrupts a run of missed child observations.
The [journal](../../integrations/zigbee2mqtt/observer/observe.cjs) can now
distinguish ZCL headers and route outcomes. Header classification does
not verify an attribute value. The [follow-up trial](../evidence/ingress.md)
identifies the Ethernet AP for each accepted secured NWK packet. Keep
that timeline separate from delivered ZCL events without a shared ID.
Independent component health and the HTTP API remain open.
