# ADR 0012 — Fabric Panel observations

**Proposed, 2026-12-15.** Start with a read-only, local view of one
[Linux-owned PAN](0009-coordinator-placement.md). Keep device controls
and automations in [Zigbee2MQTT or Home Assistant](0007-managed-zigbee2mqtt.md).
The panel can disappear without affecting routing, admission or monitoring.
This is an API design and [observer trial](#verification). No HTTP service
or control surface shipped with the initial trial.

**Lab implementation, December 28.** The [Linux package](../quick-start.md#4-start-the-local-panel)
now includes an optional local read-only HTTP process. It reads the
observer journal and independently subscribes to the matching Zigbee2MQTT
inventory with a separate read account. All browsers share one reader.
EventSource signals a changed summary at most once per second. The
browser also fetches every 30 seconds. Device commands, radio scans,
remote authentication and a stable public API remain out of scope.
See [isolated verification](../evidence/install.md#compose-and-the-lab-panel).

## Alpha overview

One lightweight, read-only page should answer “What is happening to
my Zigbee network?” within ten seconds of opening it on a phone or
desktop. Show these answers in order, without requiring navigation.

1. **Can I trust this status?** Lead with a plain-language summary and
   the last successful observation time. Label offline archives explicitly.
   If monitoring stops, keep the last known state dated and mark current
   health unknown. Never turn a gap into a network outage or an all-clear.
2. **Where is the problem?** Show the coordinator, monitoring service,
   client and each enrolled AP in a compact list. Put exceptions first.
   Distinguish a failed table read from loss of connectivity.
3. **Who is affected?** Count online, offline and unknown devices against
   the selected inventory. Name affected devices and show when the change
   was first observed. Separate confirmed outages from possible impact.
4. **What changed and what can I check?** Show recent relevant changes
   and recoveries. Offer a specific, safe check when supported by evidence.
   For example, if monitoring alone is stale, check the observer first.

Keep healthy rows compact. A device search or expanding a row reveals
last activity, LQI, parent and route details with their timestamps.
Use existing observations only. The alpha needs no external dashboard,
separate topology page, chart suite or administrative controls.

Public alpha requires Ukrainian and English throughout the overview,
including filters, accessible labels, empty states, warnings, recovery
steps and help. Start in Ukrainian for a Ukrainian browser locale and
English otherwise. Offer a visible UA / EN selector and remember the
choice locally. Switching languages must preserve device names, search,
filters and open details. Show when the underlying data was collected
even while the event stream is connected.

## Operator decisions

These questions guide the overview, inline details and later work.
Setup and maintenance are outside the alpha scope.

| View | First question | Evidence and next step |
| --- | --- | --- |
| Overview | Can I trust this view? | Show coordinator, observer and client independently. Show last successful sample, gaps and planned maintenance. An old observer heartbeat makes dependent readings stale. |
| APs | Is one area affected? | List each enrolled AP, its last authenticated exchange and last successful table read separately. Show recently associated devices as potentially affected. Check the other APs before concluding a wider outage. |
| Device | Which point handled my sensor? | Show last frame and last attribute report separately. Beside them show the observed parent, neighboring radios with LQI and the coordinator's next hop, each timestamped. Only a correlated ingress observation can name the receiving AP. |
| Timeline | What changed during the last day? | Filter by AP, device and event. Show gaps, joins, leaves, parent and route changes separately. Keep command queue time, delivery and state verification distinct. Mark an unconfirmed command as unresolved. |
| Setup | Can this AP join? | Show [enrollment](0011-ap-enrollment.md) phase, transaction, expiry and reason for a blocked step. A discovered candidate is outside the trusted inventory. A revoked identity stays retired. |
| Maintenance | Can I restart, replace or restore? | Show component versions, startup blocks, independent NWK and APS limits, key update progress and latest backup verification time. Missing proof of freshness blocks recovery. Revocation cannot erase credentials on a lost AP. |

## Monitoring views

Use the following metrics to investigate issues. Extended counters,
latency distributions and export can follow the alpha.

**Proposal, 2026-12-27.** Start with the local read-only view. Keep
collection independent of the browser. A future Prometheus exporter
could serve the same aggregates for Grafana without exposing device
names or addresses. The HTTP framework and packaging remain open.

| View | First observations | Additional measurements to validate |
| --- | --- | --- |
| AP health | Last authenticated traffic in each direction, configured link cost, neighbor survey age and observed children. | Time to transport ACK, retries, exhausted sends, replay rejections, queue depth and drops per AP. Show radio TX and RX frame rates separately from measured channel occupancy. |
| Device paths | Compare [incoming packets](../evidence/ingress.md) by AP with router-side LQI, observed parent and sampled outbound next hop. Keep ambiguous sources separate. | Build a [failover timeline](../development.md#ethernet-failover) with detection, route changes, first confirmed response and recovery. Show elapsed time only for correlated events. |
| Stack health | Survey gaps, table read failures and retry outcomes. | Count route discoveries, MAC and NWK delivery errors and buffer drops. Report p50, p95 and p99 separately for transport ACK, APS confirmation and a matching application response. |

Define the measurement window, start and end events, sample count and
timeouts for each distribution. Separate retries from first attempts.
An ACK timeout alone cannot locate packet loss. A silent observer leaves
AP health unknown. Validate degraded and offline thresholds against
idle periods, one-way loss and storage delays before assigning states.

## Inventory over time

Calculate membership and availability at the selected observation time.
Key each device by a stable opaque identity within the PAN. Preserve
earlier names and membership when devices leave or return. A replacement
can reuse a name. Losing power changes availability independently of
membership. Only compare complete inventories. A partial inventory
leaves membership uncertain. A change between snapshots establishes
when it was observed and cannot establish its exact time or cause.
Show the actual time range of traffic samples and the observation
time of radio measurements independently of inventory changes.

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

**Private pilot, 2026-12-27.** The [single-page trial](../evidence/clients.md#pilot-network-overview)
uses the existing authenticated summary and a
[read-only event stream](../evidence/clients.md#bilingual-overview-and-live-events)
on the lab host. It estimates
connectivity from recent observations. Its page shares the client's
HTTP service, so a client outage can also make the page unreachable.
The proposed independent API remains unimplemented.
