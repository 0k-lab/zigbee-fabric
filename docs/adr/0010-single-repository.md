# ADR 0010 — One repository for Zigbee Fabric

**Accepted 2026-12-14.** The owner chose the existing workspace
to preserve continuity between Codex sessions.

The [root Cargo workspace](../../Cargo.toml), [firmware](../../firmware/README.md),
[Zigbee2MQTT adapter](../../integrations/zigbee2mqtt/README.md), shared build
scripts, decisions and tests evolve together. A single checkout gives a
session the source and the evidence behind it. Separate forks would
require coordinating versions across several checkouts. The tradeoff
is that this repository must track upstream changes and licenses explicitly.

The [research index](../../research/README.md) links current findings.
Store retired prototypes and sensitive operational records privately.
Keep local deployment and recovery tools in ignored `.local/` with their
site tests. Shared checks must run from a fresh checkout. Keep source pins and test outcomes in
[docs/evidence](../evidence/README.md). Preserve [PROGRESS.md](../../PROGRESS.md)
as the entry point. Work directly on source files in the repository.
An independently prepared SDK and dependency cache is still necessary
for the board builds and offline integration harness.

[Repository verification](../evidence/monorepo.md) covers the imported
tree and local trials. [Source provenance](../../THIRD_PARTY.md) records
the upstream license scope. This decision makes no change to the
[network design](0009-coordinator-placement.md) or running hardware.
