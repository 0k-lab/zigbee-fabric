# Source provenance

The root Cargo workspace, Rust crates, [ESP32-S3 host](firmware/esp32-slzb/)
and [OpenThread glue](firmware/glue/) derive from
[Ziggurat](https://github.com/t3hk0d3/ziggurat/tree/c1cb5255f66cc78a7696fbf418152bfaa251fe4a)
under the [Apache License 2.0](LICENSE.ziggurat.md). The imported source
is the project's [modified Path 1 tree](docs/evidence/path1.md), reviewed
on 2026-12-14. Changes include ZLS2 transport, durable state, managed
coordinator startup, AP provisioning and integration tests. The firmware
build wrapper uses this repository's layout.

The [vendored radium 0.7.0](third_party/radium-0.7.0/) retains its
[MIT license](third_party/radium-0.7.0/LICENSE.txt) and the Xtensa target
classification used by the [embedded build](crates/ziggurat-ot/Cargo.toml).

Cargo and npm resolve additional dependencies through their lockfiles.
The [Zigbee2MQTT integration](integrations/zigbee2mqtt/README.md) stages
pinned npm packages locally. SDKs, generated images, keys and installed
dependency trees stay outside version control. Check each upstream
distribution's terms before publishing any binary or combined package.
This record does not choose a license for the owner's original code.
