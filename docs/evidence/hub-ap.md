# Reusing SMHUB Slot 2 after handover

2026-12-14. **Simulated runtime behavior. Physical reuse remains blocked.**
After [handover](handover.md) the coordinator keeps the MG21 factory
EUI. Reusing it on the AP would duplicate a Zigbee identity and risk
reusing security counters under the same network key.

The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
accepts `--hub-radio-eui` only for an existing loopback fabric. The radio
must match the coordinator's original EUI. The router needs a distinct,
locally administered unicast EUI and a free short address. The
[fixture](../../crates/ziggurat-server/src/hub_ap.rs) checks the counter
floor, saved network tables and prior issuance. It reserves the new EUI,
writes private router and transport state with a fresh per-AP key and
leaves the coordinator snapshot and active registry unchanged. Use only
synthetic data and one provisioner at a time.

## Reproduction

Darwin 27.2 arm64, Rust 1.100.1, base `5b46579` plus these changes.
From the repository root with locked dependencies cached, run ten times.

```sh
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
```

An immediate send timed out at five seconds (`build/hub-ap-auto.log`).
The final test accelerates link-status broadcasts until both APs and
the radio-free coordinator see the expected peer addresses and positive
link costs in both directions. The stack chooses routes. All ten runs
passed 3/3 (`build/hub-ap-{1..10}.log`). Each verified five APS payloads
over authenticated loopback UDP, one in each direction per AP and an
extra send to Slot 2. Both routers use isolated simulated radios. The test models
the SLZB from its generated configuration. It does not exercise ESP
firmware, physical joins or natural discovery time.

## Hardware gate

[Spinel apply_config](../../crates/ziggurat-phy-spinel/src/lib.rs) writes
`Mac154Laddr`. Verify readback after configuration and reset on MG21,
on-air addressing, source matching, sleepy polls and local ACKs with the
new EUI. [restore_router](../../crates/ziggurat-server/src/satellite.rs)
requires a factory EUI match. The [mixed PSK runtime](../../crates/ziggurat-server/src/main.rs)
disables local RF and rejects satellite mode. A dedicated AP role must
pin both identities, protect counter leases against rollback and fence
the previous coordinator before enabling RF. No hardware was accessed.
