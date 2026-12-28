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
With its direct UDP path blocked, [SLZB answered a Zigbee query through
SMHUB](docs/evidence/stability.md#slzb-answered-over-zigbee-during-a-longer-interruption).
After [power loss](docs/evidence/stability.md#december-24-power-loss)
the coordinator and SLZB resumed traffic. Slot 2 [resumed after review](docs/evidence/hub-restart.md#first-reviewed-start).
Unattended recovery of both APs and delivery across isolated radio
zones still need physical verification.
Keep existing networks separate.
[Hardware results and limits](docs/hardware.md)

## Start a lab

[Docker Compose quick start](docs/quick-start.md) · [Українською](docs/quick-start.uk.md) · [Radio setup](docs/radios.md)

Start with a spare **SLZB-06Mg24U**. For a second zone, another
standalone SLZB lets you keep a working hub intact. SMHUB Essential
Slot 2 is an [advanced option](docs/radios.md#smhub-essential-slot-2)
that requires exclusive access to the internal radio.

The Linux alpha package includes Zigbee2MQTT with the Fabric adapter,
the observer and an optional local UA/EN panel. Use an existing MQTT
broker. Start the host on native Linux with Compose or in a
[Debian 13 systemd guest](integrations/systemd/README.md). Prepare the
AP separately. The [alpha release workflow](.github/workflows/linux.yml)
prepares two Linux archives and a [U r1.73 kit](docs/radios.md#download-the-s3-image)
with a ready-to-flash ESP32-S3 image for blank installations. The kit
builds the MG24 application locally with the vendor tools. The standard kit
has no OTA. The [experimental signed profile](docs/adr/0013-release-signing.md)
supports one project-signed S3 update for multiple APs. This [first boot](docs/evidence/esp-port.md#fresh-slzb-u)
has passed host tests and still needs a physical trial.

## Known issues

**The first command during Ethernet failover can time out even when the
device receives it.** The route back to the coordinator may still be
recovering when the device sends its APS acknowledgement. Check the
device's actual state before retrying, especially for commands such as
`toggle`. In a [physical trial](docs/evidence/stability.md#slzb-interruption-after-the-routing-update)
all three devices answered during the first round, starting 8.6 seconds
after the interruption. Two other reads timed out in Zigbee2MQTT even
though fresh states arrived. Recovery requires a working radio path to
another AP.

**A signed SLZB update can finish even if the HTTP reply is lost.**
After reboot, check the running ELF, selected boot slot and fresh AP
traffic before considering another upload. The [paired ESP32-S3 update](docs/evidence/update.md#paired-s3-update-on-an-enrolled-u)
also exposed the installed MG24 version. Writing the MG24 is a separate
operation that still needs hardware validation.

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
