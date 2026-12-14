# Zigbee Fabric

Zigbee Fabric extends one Zigbee PAN across Ethernet-connected access
points. One coordinator and Trust Center manage the network. Each AP
handles local radio timing, including acknowledgements and sleepy-device
polls. Standard Zigbee devices join near an eligible router.

**Current status.** The [Linux coordinator](crates/ziggurat-server/)
starts without a local radio. The [software trial](docs/evidence/path1.md)
verified 64 authenticated transport peers and a separate two-zone Zigbee
simulation. Physical testing has used one remote SLZB and the SMHUB
pilot. [Multi-AP hardware acceptance](POC_PLAN.md#path-1-acceptance-plan)
is still pending.

## Start here

Read [progress](PROGRESS.md) and [the acceptance plan](POC_PLAN.md)
for the next engineering task. Build the host with Rust 1.98 or later.

```sh
cargo build --locked -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo test --locked --workspace --all-targets -- --skip mdns_discovery --test-threads=1
```

The [full checks](tools/README.md) also exercise a C firmware peer,
Zigbee2MQTT and isolated Linux simulations. See [test PAN operations](docs/operations.md)
before provisioning test identities.

## Workspace

| Open | For |
| --- | --- |
| [crates/](crates/README.md) | Linux coordinator, Trust Center, transport, simulator and embedded stack |
| [firmware/](firmware/README.md) | ESP32 host and Silicon Labs radio builds |
| [integrations/zigbee2mqtt/](integrations/zigbee2mqtt/README.md) | Managed adapter, observation and tests |
| [tools/](tools/README.md) | Shared builds and integration checks |
| [docs/](docs/README.md) | Architecture, test network operations and evidence |
| [research/](research/README.md) | Original brief and historical references |

Site automation and private lab records stay in ignored `.local/` on
the operator's machine. Shared tests use synthetic identities. Keep
live credentials, captures, backups and state outside Git.

See [physical results](FEASIBILITY_REPORT.md), [risks](RISKS.md),
[hardware constraints](HARDWARE_RECOMMENDATION.md) and [licensing](THIRD_PARTY.md).
