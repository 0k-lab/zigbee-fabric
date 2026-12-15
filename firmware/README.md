# Access point firmware

The [ESP32-S3 host](esp32-slzb/README.md) runs the Ethernet router and
either the [original stack](../crates/ziggurat-ot/) or the enrolled
[public driver build](../docs/evidence/esp-port.md) using
[OpenThread glue](glue/). The MG24 runs a radio coprocessor image.
The [Silicon Labs guide](silabs-rcp/README.md) covers staging the radio
project and checking application images.

Use `sh firmware/esp32-slzb/test-host.sh` for the local codec check.
The [full host suite](../tools/README.md) also exchanges encrypted
packets between the Rust and C implementations.

[Hardware constraints](../docs/hardware.md#next-hardware-test) apply to all
physical work. Installation and recovery require board-specific evidence,
a private backup and separate approval. Preserve the running pilot.
