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

## Compose and the lab panel

**2026-12-28, host and simulation evidence.** Exported the working tree
at `cdd4a21` plus the lab changes without ignored files. Darwin 27.3
arm64, Rust 1.100.1, cargo-zigbuild 0.24.1, Zig 0.17.1, Python 3.15.2,
Node 24.13.0, npm 11.19, Docker 29.10.2 and Compose 5.8.1 on OrbStack.
From the export root with cached dependencies, Linux Node archives as
[pinned by the packager](../../tools/package-linux.sh), the two musl
targets and playwright-core 1.65.1 on NODE_PATH with its browsers, run

```sh
npm_config_offline=true sh tools/test-client.sh
node --test tools/test-panel.cjs
python3 -IB integrations/systemd/test_update.py -v
sh tools/package-linux.sh arm64 "$NODE_ARM64_TAR_XZ"
sh tools/package-linux.sh amd64 "$NODE_X64_TAR_XZ"
```

79 client tests, 11 frontend tests and nine update cases passed. The
[browser check](../../tools/test-panel.cjs) passed in Chromium and WebKit
at widths 375 and 1280 with synthetic data. It exercised UA/EN selection,
persistence, filtering, changing inventory, device outage, AP loss,
a table reply without fresh ingress, recovery and stale monitoring.
The [MQTT test](../../integrations/zigbee2mqtt/tests/panel.test.cjs)
observed zero viewer publications. No human usability timing was measured.

Both architectures ran the [offline installer checks](../../integrations/systemd/test-install.py)
with Linux Node 24.24.0, Zigbee2MQTT 2.14.4 and Herdsman 11.3.0 in
Docker with networking disabled. The coordinator held the single-owner
lock and started with admission closed. The panel matched the empty
inventory and flagged missing monitoring.

**Fresh Compose directory, arm64.** Rehearsal archive SHA-256
`75b476cfd417ecfffb4d2591ad48c93d94e88284d31fcdeb051b3e61c1e57f5c`
predates the bundled guides and the cleared-availability fix. Repeated
the Compose rehearsal from scratch after both changes. Final local
archive SHA-256 digests were
`337eaf49d1d4a0539d82c256d2d8e0d9eb0cb1b354489e48508ccd8dcdbb267e`
(arm64) and
`823063984c782ac15b802b31a1fe39b1312e45680bc47dea3b5b7140e45a82bc`
(amd64, offline installer checks only). Both carried the guides,
Docker files and the tested viewer. Follow
[host steps 2–4](../quick-start.md#2-prepare-the-matching-package) with
the example identities, a private empty state directory and a synthetic
broker at `mqtt://127.0.0.1:28884` under `test/zigbee2mqtt`.
Validate the default file with
`docker compose --profile setup --profile panel config -q`.
For the offline run only, put the [broker fixture](../../integrations/systemd/test-broker.cjs)
in a service named `lab` with `network_mode: none`,
`net.ipv4.ip_nonlocal_bind=1`, the test client and a disposable copy of
the synthetic client configuration. Override networking on all four
runtime services with `network_mode: service:lab`. Check the effective
configuration before starting. From the extracted docker directory run

```sh
labcompose() { docker compose -f compose.yaml -f offline.yaml --profile panel "$@"; }
sha256sum state/pan/aps.txt state/pan/coordinator.conf > identity
labcompose up -d --no-build
labcompose exec -T panel python3 -IBc 'import urllib.request; print(urllib.request.urlopen("http://127.0.0.1:8787/stats").read())'
labcompose stop panel
labcompose ps
labcompose stop zigbee2mqtt observer
labcompose restart coordinator
labcompose up -d --no-build
sha256sum -c identity
labcompose logs
labcompose down
```

A second init refused the nonempty directory. Both starts showed one
registered AP with no radio, a fresh coordinator table, an online bridge
and zero joined devices. Stopping the panel left the three other services
and fixture broker running. The two file hashes matched. NWK / APS
startup counters moved from 2 / 1 to 4,098 / 4,097.

**Fresh Debian 13.8 arm64 LXC, systemd 257.13.** Installed the initial
arm64 rehearsal archive with synthetic addresses on loopback, Mosquitto and a separate
viewer account restricted to the two bridge topics. An initial transient
unit could not open its credential file. Repeated the
[documented unit commands](../../integrations/systemd/README.md#optional-read-only-panel)
using a root-owned mode 0640 configuration readable by the observer group.
The service was active, inventory valid, observer fresh, one AP registered
and zero members present. After `systemctl stop fabric-panel` all three
original units remained active. The guest was disposed of.

**Offline radio files.** Used the original `u` profile of the [U build sequence](../radios.md#prepare-the-mg24-application)
with ESP-IDF 5.5.6, esptool 4.14.0 and no owner pin. The application was
1,184,096 bytes. The 16 MiB merged image had erased bytes throughout
[0x9000, 0x20000) and SHA-256
`aa86ecc139bbabcc850c0bfb4bf590c86b7f1d4aad2d8d9733a4b9de5ff2797f`.
Staged MG24 U and MG21 with Simplicity SDK 2025.6.3. Only the MG24 U
was built. Its staged inputs matched the saved SLC project byte for byte.
Reused the generated makefiles with Arm GCC 12.2.Rel1. Generated templates
warned about RAIL PTI and EUSART configuration. The project compiler
flags selected EUSART0 TX PA5, RX PA6, CTS PB1 and RTS PB0. Comparing an
older GBL to the new S-record failed on eight build-date bytes. Recreated
the application-only GBL with Commander and verified its round trip with
`--profile im48-u`. The 123,164-byte GBL had SHA-256
`84767ee648f41df191803e403dc060c7be286fc49d1d741221ad46ce192b4c51`
and 123,076 program bytes within [0x08006000, 0x080240d4).

These checks leave fresh SLC generation, native host networking,
physical flashing, RF traffic and Home Assistant discovery on a live
installation unverified. No radio image was distributed or installed.

## Linux release inputs and AP kits

**Local rehearsal, 2026-12-28.** Fabric `f628772` plus the first-boot and
packaging changes. Darwin 27.3.0 arm64, Rust 1.100.1, Node 24.13.0,
Docker 29.10.2. Used the cross-build prerequisites above, a clean tree
and the pinned Node 24.24.0 Linux archives. From the repository root with
populated caches, the x86 sysroot and the two Node archives set as absolute paths

```sh
export ZIGGURAT_GIT_VERSION=local-lab SOURCE_DATE_EPOCH=1797120000
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="--sysroot=$X86_SYSROOT"
npm_config_offline=true sh tools/test-client.sh
sh tools/package-linux.sh arm64 "$NODE_ARM_TAR"
sh tools/package-linux.sh amd64 "$NODE_X64_TAR"
sh tools/package-sources.sh
actionlint .github/workflows/*.yml
```

The client suites passed 79 and 11 tests. Both architectures passed the
[isolated install test](../../integrations/systemd/test-install.py) including
the independent Slot 2 first AP, closed admission, empty panel and restart.
The arm64 archive was rebuilt after updating the guides. Both final archives
contained the direct SLZB instructions, resolved local guide links and 158
Rust dependency entries in `licenses/rust.txt`. Local SHA-256 values

| Linux archive | SHA-256 |
| --- | --- |
| amd64 | `acc926554f22fe91bd5d5a335f3db63603862ebd0a50ebadbbbf8459644a9c72` |
| arm64 | `0e5daf30f5c4162ac1c64c2c7722a9e2722c4c4b80ad92964bb401f984e8c6b2` |

For each architecture, ran the [kit issuance command](../../tools/test-slzb-kit.sh)
in the corresponding Linux container with networking disabled, the same pinned
Python image as the packaging script and both release executables mounted
read-only. The first unprivileged bind mount could not execute the binaries.
The default container user could. Passed each resulting directory as
`FABRIC_TEST_KIT` to the same native host test command. Both runs passed
[all 33 tests](esp-port.md#fresh-slzb-u).

The [source packager](../../tools/package-sources.sh) produced the project
archive and four upstream archives. Each contained implementation sources.
See [license review](../licenses.md#linux-package-review) for unresolved
checks. Both workflows passed actionlint 1.7.12 locally. This exercise did
not create a tag, run hosted jobs or publish assets.

## U release kit and dependency sources

2026-12-29, Darwin 27.3 arm64, based on `19a46e7`. Used the same
[Linux prerequisites](../../tools/README.md#linux-alpha-archives) and
offline caches as above. Ran the client tests, both Linux package
commands and the source packager from the checkout root. Both CPU
targets passed isolated install and restart and rejected the other CPU.
After adding the development-only JS parser, the client suites passed
80 and 11 tests. Source packaging reported `Verified 23 frontend locale files`.
The [license inventory](../licenses.md) records why the tag alone was
incomplete. No frontend JS was executed to recover the JSON.

Ran the [S3 build sequence](update.md#restart-reply) in a separate
clean source tree with `ZIGGURAT_GIT_VERSION=19a46e7-lab` and
`SOURCE_DATE_EPOCH=1797120000`. The merged 16 MiB image SHA-256 was
`63708b7954bb62e4e344053a2bcaaea2850b58d451447073bc543039c72ccd48`.
The archive included the recipe and 89 normal Rust dependency notices.
These are lab results. Use the manifest of the actual release for installation.

From the extracted kit ran `sh mg24/build-im48-u.sh`. SLC CLI 6.0.22
ran in an offline Linux arm64 container with JRE 21.0.6, configured
Python and ZAP tool paths, the 2025.6.3 SDK and matching Linux Arm GNU
12.2.Rel1 tools. The SLC wrapper used `--no-daemon --no-cache --ignore-slt`.
Native Arm GNU 12.2.Rel1 and Commander handled compilation and GBL
creation and parsing on the Mac. The generated EUSART header warned
about missing generic pin configuration. Checked the board definitions
in the generated project makefile and baud and flow control in the header.
The application-only GBL was 123,164 bytes, SHA-256
`1d61a039901ab4275e9d378d496b292d4bcb1d0b89db640860d6597f122a81ce`.
The 123,076 program bytes matched both S-records, starting at 0x08006000
with erase end 0x08026000. No GBL was included in the public kit.
No board, production broker, release tag or public upload of binaries
was involved in this rehearsal.

## Hosted draft and packaged Docker setup

2026-12-29, commit `17df956591db300548cdf5caf114108c517e06ad`.
The [manual rehearsal](https://github.com/0k-lab/zigbee-fabric/actions/runs/52543433299)
ran from main at 14:39:14–14:48:26 UTC. The
[Linux workflow](../../.github/workflows/linux.yml) used Ubuntu 24.04
on native amd64 and arm64, Rust 1.100.1 and Node 24.24.0. Both ran
`sh tools/test-compose.sh "$arch"` against the freshly packaged kit.
Both logged `Packaged setup, separate broker accounts, closed admission and panel OK`.
The [S3 workflow](../../.github/workflows/firmware.yml) tested disposable
keys and produced a separate plain USB kit. The draft job waited for all
three jobs. From the checkout root with authorized maintainer access,
the commands were

```sh
gh workflow run linux.yml --ref main -f preview=true
gh release view preview-17df956591db --json isDraft,isPrerelease,tagName,targetCommitish
gh release download preview-17df956591db -D "$out"
(cd "$out" && shasum -a 256 -c SHA256SUMS)
git ls-remote --tags origin 'refs/tags/preview-*'
```

GitHub reported a draft prerelease targeting the exact commit. There
was no preview tag ref. All eight archives matched the manifest. All nine
downloads matched the asset digests from GitHub. The manifest SHA-256 was
`d44002058d664ad123c01b1f9ff5db3acbf50c0d7e8a5ed7bdc5fa357411ecd6`.
These identifiers describe this unpublished rehearsal only.

Both inner payload checksums passed. Inspected the installer, notices,
project and four client source archives, including 23 frontend locale
files. The U kit had a single 16 MiB blank-state S3 image, SHA-256
`39c1a0eedb0a8a292a3a71b26bc4675ba84ff0f245ec7ca6eb6ec81f5b6dbeb5`,
no OTA route and no MG24 binary. The MG24 recipe still needs a local build.

Repeated on Darwin 27.3 arm64 with Docker 29.10.2 and Compose 5.8.1.
After `sh tools/test-client.sh` in the isolated setup workspace, placed
the downloaded arm64 archive in `build/release/` and ran
`sh tools/test-compose.sh arm64`. The [installer](../../integrations/docker/setup.sh)
rejected a shared broker account, accepted separate accounts, generated
a private configuration and started all four services. The panel saw
the inventory and the observer. Repeating setup stopped at the existing
state guard. This used a separate broker fixture in a network namespace
without external connectivity. Native LAN binding, a real AP, external
broker ACLs and the version-tag trigger remain separate checks.
