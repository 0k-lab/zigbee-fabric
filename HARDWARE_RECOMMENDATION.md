# Hardware recommendation

**Purchase gate closed. Additional spend authorized is zero.** Continue
the [software trials](POC_PLAN.md#path-1-acceptance-plan) on Linux.
The [coordinator](docs/adr/0009-coordinator-placement.md) needs durable
storage and Ethernet. It runs without a local Zigbee adapter.

The existing pilot uses one SLZB-06Mg24U and the SMHUB Essential's
Slot 2 MG21. Preserve that deployment and production Slot 1.

The first physical cross-zone test needs **two dedicated SLZB-06Mg24U
APs** with ESP32-S3 hosts, MG24 radios and the same router firmware.
Only one is currently available and it serves the pilot. The test
remains blocked until two units are available for isolated use and
the owner separately approves the experiment.

Before any approved installation, verify each board revision, fitted
memory, UART flow control and factory images. Confirm independent
recovery for both processors and keep backups private. Provision unique
identities and credentials. See the [firmware guide](firmware/README.md)
and [mixed trial results](FEASIBILITY_REPORT.md).
