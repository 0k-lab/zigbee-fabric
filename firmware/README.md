# Access point firmware

The [ESP32-S3 host](esp32-slzb/README.md) runs Ethernet and Zigbee.
Both the [original stack](../crates/ziggurat-ot/) and the
[public driver build](../experiments/esp-public/) use
[ESP-IDF OpenThread glue](glue/). The MG24 runs a separate radio
coprocessor image.
The [Silicon Labs guide](silabs-rcp/README.md) covers staging the radio
project and checking application images. An opt-in [paired build](esp32-slzb/README.md#mg24-updates-on-an-enrolled-u)
can carry a reviewed IM48-U application for signed MG24 maintenance.
Its recovery procedure still needs hardware validation.

Use `sh firmware/esp32-slzb/test-host.sh` to check the codec, peer
changes and persistent state recovery with simulated storage faults.
The [full host suite](../tools/README.md) also exchanges encrypted
packets between the Rust and C implementations.

[Hardware constraints](../docs/hardware.md#next-hardware-test) apply to all
physical work. Installation and recovery require board-specific evidence,
a private backup and separate approval. Preserve the running pilot.
