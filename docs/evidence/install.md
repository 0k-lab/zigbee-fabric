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
