# Fresh guest staging

2026-12-14, base `47e237d` plus installer and client changes. Darwin 27.2
arm64, Python 3.15.2. The [stager](../../integrations/systemd/stage.sh)
used the prepared amd64 binaries, tested adapter tree and Linux Node
24.24.0. SHA-256 of the executable extracted from the
[Linux x64 archive](https://nodejs.org/dist/v24.24.0/node-v24.24.0-linux-x64.tar.xz)
was `33a44002e9325102d5c6b62ded489d780fa5de598991538bc3c83187718ce48f`.
The observed payload SHA-256 was
`7c2f45dcc786395f48793cd7d4938204ec5edc9afe8c571d2d0816505c0d742d`.
Tar timestamps and build metadata vary between runs.

From the repository root, prepare the
[package](../../integrations/systemd/README.md#prepare-the-package)
with the host checks complete. Use `build/guest-verified` as the output
directory. Run this test on the resulting package.

```sh
docker run --rm --network none --platform linux/amd64 --read-only \
  --tmpfs /tmp:exec,mode=1777,size=512m \
  -v "$PWD/build/guest-verified:/bundle:ro" -v "$PWD/integrations/systemd:/check:ro" \
  python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 \
  python3 -IB /check/test-install.py /bundle
```

The [offline test](../../integrations/systemd/test-install.py) ran under
amd64 emulation in Debian 13. It loaded the managed adapter with the
packaged Node, generated a synthetic PAN with the specified AP endpoint,
checked the zero key placeholder and both discovery settings, and rejected
a second provisioning attempt. Switching the release symlink preserved
all PAN files and a synthetic client database byte for byte.

The test then emptied the synthetic AP registry, started the packaged
coordinator with an explicit temporary `--fabric` directory and waited
for `READY=1`. The fresh-install guard detected that process. The
[observer](../../integrations/zigbee2mqtt/observer/watch.cjs) connected
over loopback, recorded a heartbeat, coverage and a clean stop. The test
checked the identity-only config, stable aliases and rotation to four
private files with a reduced 140-byte limit. Duplicate provisioning
prints an expected error about a new `--output` directory.
The packaged registry tool verified one issued AP on disk before clearing
the synthetic inventory and zero live APs afterwards. Local logs in
`build/stability-{stage,smoke}.log`.

Debian 13 systemd 257.13 also verified all three templates with the
units and executables mounted in an isolated amd64 guest as in the
[guest checks](guest.md).

```sh
systemd-analyze verify ziggurat@0200000000000001.service \
  ziggurat-z2m@0200000000000001.service ziggurat-observer@0200000000000001.service
```

## Home Assistant boundary

The ACL test below describes the earlier broker-managed lab installer.
Current packages leave access control to the existing broker operator.

The [frontend fixture](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
verified retained MQTT discovery for a simulated light, including state
and command topics. In a separate network namespace on Debian 13.8 amd64,
Mosquitto 2.0.21 enforced the generated ACL with synthetic credentials.
The private harness used `unshare -n bash -se`, loopback only, port 28884
and MQTT v5 QoS 1. HA read retained discovery and state and wrote device
set/get and discovery status. Writes to admission, device removal,
state, discovery config and another base topic were denied. Anonymous
connections failed. The pilot broker and HA instance were outside this test.

**Open checks.** Run init, update, systemd reboot, a real HA client and
device traffic together on a fresh isolated guest before wider use.
The [guest startup test](guest.md) covered coordinator notification and
simulated crash recovery separately.

## Standalone alpha package

**Isolated Linux rehearsal, December 27, 2026.** Darwin 27.3 arm64
build host, Rust 1.100.1, Node 24.13.0, checkout `2429345` plus working
changes. Debian 13 amd64 under OrbStack emulation, packaged Node 24.24.0,
driver `86662bd`. Build the [standalone package](../../integrations/systemd/README.md#prepare-the-package).
With the staged development dependencies still present, run from the root.

```sh
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
docker run --rm --network none --platform linux/amd64 --read-only \
  --tmpfs /tmp:exec,mode=1777,size=768m --sysctl net.ipv4.ip_nonlocal_bind=1 \
  -v "$PWD/build/guest:/bundle:ro" -v "$PWD/integrations/systemd:/check:ro" \
  -v "$PWD/build/zigbee2mqtt:/test-client:ro" \
  python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 \
  python3 -IB /check/test-install.py /bundle
```

The container has loopback only. The namespace-local bind setting lets
the coordinator use a synthetic LAN address without a physical network.
The temporary Aedes broker loads from the test mount. Zigbee2MQTT and
its adapter load from the packaged runtime.

The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
passed six tests. New standalone provisioning creates a private directory
exclusively, reserves zero for both coordinator counters, and seals only the
freshly generated empty v2 checkpoint. The existing transfer validator
imports the empty registry before AP issuance. Existing transfer, replay
and floor checks remain in force. The package then uses the ordinary
registry enrollment path. A second initialization with another AP identity
failed without altering the existing files.

The [smoke test](../../integrations/systemd/test-install.py) verified one AP
on disk and in the running coordinator. Zigbee2MQTT reported the expected
coordinator, PAN, channel and closed admission over MQTT. A concurrent
owner failed to start. Both service starts sent `READY=1`, and NWK / APS
startup counters advanced from 2 / 1 to 4,098 / 4,097. The earlier package
also passed its existing isolated recovery and observer checks. The three
standalone unit templates passed `systemd-analyze verify` in Debian 13.8.

This rehearsal launched the binaries directly. A full root installation
with apt, service users, a running systemd manager, upgrade, guest reboot
and a physical AP remains open. No live network was changed.

### Operator-managed MQTT broker

On December 27 the two package variants were rebuilt and retested with
the same commands and environment above. The installer keeps the pinned
Zigbee2MQTT client and local Fabric adapter. Neither package installs,
configures or starts a broker. The standalone client authenticated against
the test-only Aedes process at `mqtt://127.0.0.1:28884` and published
`online` under `test/zigbee2mqtt/bridge/state`. The fixture independently
checked the credentials, prefix, PAN, channel, identity and closed admission.
Both packages passed the configuration checks including rejection of embedded
credentials, invalid ports, wildcard topics and empty passwords with a user.
The standalone units passed systemd verification again.

The tests used an isolated loopback connection. They did not exercise
a remote broker, TLS handshake, real broker ACLs or Home Assistant.
The [installation guide](../../integrations/systemd/README.md#first-installation)
describes the broker settings and discovery permissions.

### Two-architecture rehearsal

On 2026-12-27 a clean export of the candidate files at `2429345` plus
working changes used the Darwin arm64 toolchain above, npm 11.19.0,
cargo-zigbuild 0.24.1, Zig 0.17.1 and prepopulated dependency caches.
No pilot configuration was exported. From that root, with both musl
targets installed, run

```sh
npm_config_offline=true sh tools/test-client.sh
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
cargo test --offline --locked --workspace --all-targets --features linux-ap --manifest-path coordinator/Cargo.toml
sh firmware/esp32-slzb/test-host.sh
sh tools/package-linux.sh arm64
sh tools/package-linux.sh amd64
```

The [packager](../../tools/package-linux.sh) used cached official
[Node 24.24.0](https://nodejs.org/dist/v24.24.0/SHASUMS256.txt)
archives as its optional second argument. Both binaries were cross-built
for each architecture. Rust panic locations exposed absolute Cargo cache
paths on the first pass. Both packages were rebuilt with path remapping.
The final payloads passed the path check and rejected the other guest
architecture. Both passed the [isolated check](../../integrations/systemd/test-install.py)
with the pinned Debian Python image above and matching Docker platform.
Zigbee2MQTT authenticated against the test broker, admission remained closed
and the coordinator advanced its counters on restart.

Gitleaks 8.30.1 found no matches in 65 commits or the candidate export.
The client suite passed 73 + 11 tests and the provisioner passed six.
The [workflow](../../.github/workflows/linux.yml) was linted with actionlint
1.7.12. This exercise did not run GitHub Actions, create a tag, publish
a release or boot a guest. Native hosted builds, full installation,
upgrades and hardware remain separate checks.

With the matching release binaries mounted as `/bin/fabric-coordinator`
and `/bin/zloe-provision` in each isolated container, the following
command passed all 15 registry and backup tests on each architecture.

```sh
FABRIC_IMPORTER=/bin/fabric-coordinator FABRIC_PROVISIONER=/bin/zloe-provision \
  python3 -B tools/test_ap_registry.py -v
```

The two coordinator cases marked for separate execution passed with
`sh tools/test-compat.sh` on the build host using the
[mbedTLS prerequisites](../../tools/README.md#integration-tests).
The SLZB host tests and two observer tests also passed. No AP image was
built or installed by the Linux packaging workflow.

### Release archive privacy

On 2026-12-28 the [archive wrapper](../../tools/release-tar.sh) was checked
with macOS bsdtar and GNU tar in the isolated Linux container. The previous
archives inherited filesystem owner names, numeric IDs and macOS extended
attributes. Both Linux packages were rebuilt using the commands above.
The offline installer tests passed on both architectures. Check the outer
archive and nested payload for UID and GID zero, empty owner names and no
extended attributes. Keep private observations outside the source export.

## Debian 13 guest lifecycle

**2026-12-28, isolated arm64 guests.** Tested a local standalone package
from the tree published as `14b7f46`. The archive SHA-256 was
`a56187a9339abadcbc719a0bc92a2e9b9fdbe0790ef0d66f082ca8a544ec2e71`.
The [first hosted Linux build](https://github.com/0k-lab/zigbee-fabric/actions/runs/52179256947)
passed on amd64 and arm64. That push did not produce release assets.

Both guests ran Debian 13.8 with systemd 257.13 and Python 3.13.5.
A separately installed Mosquitto 2.0.21 required authentication on
loopback. The two synthetic IPv4 addresses were bound to loopback as
well. No physical radio or existing network participated.

- An isolated LXC guest reached the Debian repositories. Its systemd
  instance restarted twice on a shared kernel. The client logged MQTT
  `ECONNRESET` on both shutdowns as the broker stopped. It stopped
  cleanly and reconnected on startup. Two kernel-related mounts failed
  before installation and remained failed in LXC.
- A fresh VM booted Debian kernel `6.12.117+deb13-cloud-arm64` three
  times with distinct boot IDs on one persistent disk, with a clean
  power-off between boots. It had no network interface beyond loopback.
  APT sources were disabled and libstdc++6 was present in the image.
  The final systemd check reported zero failed units.

From the extracted package directory as root, run the
[installation procedure](../../integrations/systemd/README.md#first-installation)
with the sample synthetic addresses, `--mqtt-server mqtt://127.0.0.1:1883`,
`--mqtt-user fabric` and `--base-topic test/zigbee2mqtt`. Supply a fresh
test password via stdin. At each checkpoint verify the current service
invocations, MQTT bridge state and identity, observer heartbeat, live AP
registry and the coordinator's `Ready` line.

| Checkpoint in each guest | NWK TX | APS TX |
| --- | ---: | ---: |
| Initial install A | 2 | 1 |
| Guest restart | 4,098 | 4,097 |
| Update to fixture B | 8,194 | 8,193 |
| Manual return to A | 12,290 | 12,289 |
| Guest restart | 16,386 | 16,385 |

All three services were enabled and active with no automatic restarts.
The bridge came online with admission closed and the same coordinator,
PAN and channel within each run. The AP registry matched one enrolled
AP. The observer correctly reported an incomplete survey with the
radio absent. Coordinator configuration, AP registry and peer file,
client and observer settings, and broker configuration retained their
hashes. Updates left the broker process running.

**Return to the original package.** B changed only the observer unit
description. The [installer](../../integrations/systemd/install.py)
refused a wrong coordinator ID and a direct return to the already staged
A digest before stopping services. After verifying that the code and state
readers were identical, the operator moved the inactive A directory aside
and used `sh install.sh update 0200000000000001` from A. The resulting
release matched the original files byte for byte. No state was restored.

This tests package switching and manual recovery with identical binaries.
Cross-version compatibility, automatic rollback, abrupt power loss,
physical device delivery and the private overview remain unverified.
The private run record retains commands, fixture scripts and journal digests.

## Interrupted update and rollback

**2026-12-28, isolated Debian 13.8 arm64.** Used the guest setup above
and the same A payload with the revised [installer](../../integrations/systemd/install.py)
(SHA-256 `119f471d0a70816c8d9e07a515a5f0a9b2dc8bf19d4595444248bdf71cd457fc`).
For the [switch tests](../../integrations/systemd/test_update.py) run
`python3 -IB integrations/systemd/test_update.py -v` from the repository
root. Nine cases passed. Both original Linux payloads also passed
the offline smoke test with the new installer.

**LXC.** Started with A installed by the original installer. An early
recovery attempt failed because systemd had unloaded the stopped units
before `reset-failed`. Removing that step allowed `recover` to complete.
A subsequent update and rollback passed. To test automatic recovery,
replace the observer command in a disposable fixture with
`ExecStart=/usr/bin/false` and regenerate the test payload checksum.
The coordinator and client started, but the observer failed its individual
active check. The update returned failure, A was restored automatically
and all three services ran with MQTT online. Startup counters advanced
from 12,290 / 12,289 to 20,482 / 20,481 across the two starts.

**VM.** Used three distinct kernel boots with a persistent disk. Fixture B
changed the observer description and appended a log message to `watch.cjs`.
From the extracted directory run the [update](../../integrations/systemd/README.md#upgrade)
with the synthetic EUI. In the guest test harness, a systemctl wrapper sent
SIGKILL to the installer immediately before the explicit daemon reload.
The live link and templates already selected B. The installer exited 137.
Power off the guest cleanly and boot it again.

1. All three units stayed disabled and inactive. Repeating the update
   reported an interrupted switch. `sh install.sh recover 0200000000000001`
   restored A and its autostart settings.
2. Repeating B's update reused the verified directory. The observer
   logged the new message. `sh install.sh rollback 0200000000000001`
   restored A. A second rollback was refused.
3. After another power-off and boot all three services started, the live
   AP registry matched disk, the bridge was online and admission stayed
   closed. The configuration hashes and five startup counter pairs
   matched the checks above. One MQTT disconnect during guest shutdown
   logged `ECONNRESET`. The client reconnected on the next boot.

This covers process termination and clean guest restarts. A three-second
systemd check cannot certify sustained health. Abrupt storage loss,
different state readers, client database migrations and physical radio
traffic remain open. Fixture scripts and logs stay in the private record.
