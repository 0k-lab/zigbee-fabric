# Architecture decisions

Start with [the current design](0009-coordinator-placement.md).
See the [test records](../evidence/README.md) for supporting evidence.

- [ADR 0006](0006-mixed-zloe.md) records the original SMHUB and SLZB trial.
- [ADR 0007](0007-managed-zigbee2mqtt.md) attaches Zigbee2MQTT to a managed coordinator.
- [ADR 0008](0008-hub-observer.md) records the original hub observer. Monitoring moved to the Linux guest.
- [ADR 0009](0009-coordinator-placement.md) selects a Linux coordinator without a local radio and a variable number of Ethernet APs. The embedded coordinator remains deferred.
- [ADR 0010](0010-single-repository.md) keeps active source, tests and shared evidence in one repository.
- [ADR 0013](0013-release-signing.md) separates firmware origin from a local decision to install it.

## Proposals

- [ADR 0011](0011-ap-enrollment.md) separates AP discovery, proof of possession and activation.
- [ADR 0012](0012-fabric-panel.md) defines a read-only Fabric Panel and its sources of evidence.
