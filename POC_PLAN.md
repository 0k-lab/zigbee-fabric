# Zigbee Fabric proof of concept

## Path 1 acceptance plan

[ADR 0009](docs/adr/0009-coordinator-placement.md) selects a Linux
coordinator without local RF and N autonomous Ethernet APs. Start with
isolated test state and fresh identities. Keep the mixed pilot running,
leave Slot 1 untouched and never copy live keys or counters into fixtures.
The [software trial](docs/evidence/path1.md) passed
managed startup, live membership changes and a two-zone simulation.
Capacity on durable storage, failure under saturation and physical
validation remain open.

1. **Start without a radio.** Launch the real managed server in an
   isolated Linux environment with no serial device or RCP. Form a test
   PAN and connect the pinned Zigbee2MQTT adapter. Check that network
   information and the coordinator address query agree on the provisioned
   EUI-64. Restart the server and verify the same PAN, Trust Center and
   peer state, with no counter reuse. Reject mismatched identities and
   unsafe state rollback before transmitting. A mock client alone cannot
   pass this gate.
2. **Grow a live PAN.** Exercise the authenticated ZLS2 path with one,
   then two, then a run-selected number of simulated APs. Vary their
   addresses and enrollment order. Add, revoke, replace and reconnect
   APs during bidirectional traffic without restarting the server or
   updating existing APs. Check each AP's credentials, replay window
   and counter persistence independently. Reject duplicate identities,
   stale packets, revoked credentials and acknowledgements from the wrong
   peer. Confirm that unaffected devices remain paired and responsive.
3. **Verify routing and capacity.** Exercise traffic between APs via
   the coordinator without pairwise provisioning. Check unicast next hops,
   broadcast deduplication and loop prevention. Confirm the map, parent
   observations and LQI follow the reporting AP after address changes.
   Disconnect or saturate one AP and measure the effect on healthy peers.
   Record AP count, workload, latency, loss, memory and queue depths at
   each step. Force resource exhaustion in a fixture and verify explicit
   refusal of new enrollment with existing traffic intact. Report the
   tested range alongside the workload. Two APs are only the first
   cross-zone case.
4. **Verify on hardware.** After separate owner approval, use dedicated
   APs in two RF-isolated zones. Shield or separate the zones and remove
   other possible relay paths. With Ethernet forwarding disabled, verify
   each transmitter locally and confirm that the opposite zone cannot
   receive its probes. Repeat in both directions. Restore Ethernet.
   Verify one extended PAN ID and channel,
   one coordinator and a single Trust Center authorizing standard joins
   through both APs. Confirm one Zigbee2MQTT instance recognizes devices
   joined in both zones. Check local sleepy-child polling, command readback,
   spontaneous reports and cross-zone traffic. Interrupt one Ethernet
   link as a negative control while maintaining AP power. Confirm that
   remote requests fail during isolation. Verify service in the other zone
   and recovery without re-pairing after link return, independent AP
   restarts and a Linux service restart. Preserve per-AP traces and
   coordinator admission records with secrets removed. Correlate timestamps
   across Ethernet captures, radio observations, UART logs and MQTT events.
   Record hardware revisions, firmware hashes, environment, exact commands,
   failures, readbacks and duplicate deliveries in the [evidence log](docs/evidence/README.md).

The [physical trial](HARDWARE_RECOMMENDATION.md) remains blocked
until two dedicated APs are available and the owner approves the
experiment. No purchase or change to the live pilot is authorized by
this plan.
