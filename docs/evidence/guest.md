# Linux guest startup and repeated load

2026-12-14, `cc87ab0`. Darwin arm64, Rust 1.100.1, cargo-zigbuild
0.24.1, Zig 0.17.1, Node 24.13.0. The static x86-64 binaries ran
under Docker emulation on Apple Silicon with networking disabled.
Use the [build prerequisites](../../tools/README.md) and run from the root.

```sh
sh tools/test-client.sh
sh tools/test-host.sh
sh tools/build-linux.sh --amd64
sh tools/test-linux.sh --amd64 8 8 32
```

The [service check](../../integrations/systemd/test-service.py)
ran the packaged command as an unprivileged user with throwaway state.
One registered AP was offline. Both starts delivered `READY=1` and
accepted a loopback connection. After SIGKILL both counter leases
advanced. A wrong identity failed without a notification.

Debian 13 systemd 257.13 verified both [templates](../../integrations/systemd/README.md)
with Node 24.24.0 at the configured path. With the executables and units
mounted in the disposable guest, the command was

```sh
systemd-analyze verify ziggurat@0200000000000abc.service ziggurat-z2m@0200000000000abc.service
```

The [integration test](../../tools/multi-ap.cjs) verified a group
broadcast verdict with one AP, rejected malformed commands and checked
the MQTT bridge identity through Zigbee2MQTT. The host checks passed
366 Rust tests excluding LAN discovery and 34 client tests including
[lighting](../../integrations/zigbee2mqtt/README.md#lighting-on-the-linux-coordinator).
Earlier movement failures are recorded [separately](scale.md).

The load used an anonymous Linux volume. Each of 32 rounds sent 64
reports through eight APs, then 56 reports through seven APs while the
eighth sent a burst of 128 probes. Probes exercise overload. Only the
reports count toward application delivery. All 3,840 synthetic reports
reached the adapter with matching payloads, no retries and a maximum
observed delay of 50.19 ms. Only 1,406 of 4,096 overload probes were
acknowledged. The busy AP answered after each burst. These checks do
not establish live PAN migration, guest boot under systemd, power-loss
recovery or delivery to physical group members.

The arm64 regression (`sh tools/build-linux.sh`, `sh tools/test-linux.sh 12 4`)
passed all three distributed tests and both report passes. The [U board
build](../../firmware/esp32-slzb/README.md#reproducible-build) with ESP-IDF
5.5.6 and the [pinned toolchain](monorepo.md) linked successfully.
With `ZIGGURAT_GIT_VERSION=cc87ab0` and `SOURCE_DATE_EPOCH` set to
the commit time, `sh firmware/esp32-slzb/build.sh u` produced application
SHA-256 `0d62509ee6b45021f2e7f693502627fac969027fb8f7b69f418dea7769fefa70`.
No firmware was installed.

Local logs are `build/fabric-{host-2,client,guest,disk,esp}.log`.
