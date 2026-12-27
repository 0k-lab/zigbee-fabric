# Zigbee Fabric

Extend one Zigbee network across rooms that cannot reach each other by radio.
Devices pair through a nearby access point (AP). Ethernet carries traffic
between APs and a Linux host running one coordinator and one Trust Center.

```text
Zigbee2MQTT ── Linux coordinator ── Ethernet ┬── AP 1  )))  Switch
                                            └── AP 2  )))  Plug
```

**Experimental.** A Linux coordinator exchanged traffic with two physical
APs, an SLZB-06Mg24U and SMHUB Essential Slot 2. With overlapping radio
coverage, devices recovered through either AP after initial read failures.
After [power loss](docs/evidence/stability.md#december-24-power-loss)
the coordinator and SLZB resumed traffic. Slot 2 [resumed after review](docs/evidence/hub-restart.md#first-reviewed-start).
Unattended recovery of both APs and delivery across isolated radio
zones still need physical verification.
Keep existing networks separate.
[Hardware results and limits](docs/hardware.md)

The [Debian alpha package](integrations/systemd/README.md) includes
Zigbee2MQTT with the Fabric adapter. Connect it to your existing MQTT broker.

## Try it without hardware

From the repository root on Linux or macOS, with Rust 1.98 or newer,
Cargo, Git and a C toolchain, run

```sh
cargo test --locked -p ziggurat-phy-zloe --test loopback managed_zls2_live_membership_and_fanout -- --exact
```

The test adds nine simulated APs, sends a broadcast and revokes one AP
while another keeps working. Look for `1 passed`. No Zigbee radio,
MQTT broker or Node.js installation is required.

[Build the coordinator](tools/README.md#build-the-coordinator) · [How it works](docs/adr/0009-coordinator-placement.md) · [Documentation](docs/README.md) · [Contribute](docs/CONTRIBUTING.md)

## License

Created by [kricha](https://github.com/kricha) using
[Ziggurat](https://github.com/zigpy/ziggurat) and the
[ZLOE branch](docs/evidence/upstream.md#source-history).
[Apache 2.0](LICENSE) · [Attribution](NOTICE) · [Third-party licenses](docs/licenses.md)
