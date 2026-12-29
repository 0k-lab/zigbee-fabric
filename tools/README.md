# Build and test

## Build the coordinator

Start with the [hardware-free test](../README.md#try-it-without-hardware).
Build both workspaces from the repository root.

```sh
cargo build --locked -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo build --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator
```

- [Fresh loopback labs](../docs/operations.md#new-lab) use the original
  `ziggurat` and `zloe-provision`. Debug binaries are in `target/debug/`.
- The [standalone Debian package](../integrations/systemd/README.md)
  uses `zloe-provision` and `fabric-coordinator`. Stage with `--standalone`
  to select this variant for a new guest.
- The [transferred PAN](../docs/operations.md#transferred-pan) runs on
  `coordinator/target/debug/fabric-coordinator`. Pass that binary as
  `--importer` to the registry and provisioning tools. Never restart
  the retired coordinator or reuse its snapshot.

Use [ap-registry.py](../docs/operations.md#ap-registry) for issued APs and
[backup verification](../docs/operations.md#verify-a-transferred-backup).
Site-specific migrations and dashboards stay outside Git.

## Linux alpha archives

Use a clean checkout per job. The [workflow](../.github/workflows/linux.yml)
uses Ubuntu 24.04, native x64 and arm64 runners, Rust 1.100.1, musl-tools,
libmbedtls-dev, Git, Node 24.24.0, npm, OpenSSL, Python 3.12+, curl,
shasum, tar with xz support and Docker. Install the Rust musl target matching
the guest. Cross builds also need cargo-zigbuild, Zig and container emulation.
For example, from the root on amd64 run

```sh
rustup target add x86_64-unknown-linux-musl
cargo fetch --locked
cargo fetch --locked --manifest-path coordinator/Cargo.toml
sh tools/test-client.sh
sh tools/package-linux.sh amd64
```

For arm64 use `aarch64-unknown-linux-musl` and `sh tools/package-linux.sh arm64`.
The last command accepts the official Node 24.24.0 Linux tar.xz path as an
optional second argument for offline builds with a cached container image.
It checks the archive hash, builds the standalone coordinator and AP tool,
stages the adapter and runs [test-install.py](../integrations/systemd/test-install.py)
on loopback. Successful archives go to `build/release/`. Use only the results
of the current successful job. See the [guest instructions](../integrations/systemd/README.md).

Pull requests, main pushes and manual runs exercise both architectures.
Linux packages include [Rust notices](rust-notices.py). Each Linux job
checks Slot 2 enrollment and passes a disposable release kit to the public
SLZB router tests. The [separate S3 job](../.github/workflows/firmware.yml)
tests an owner update, rejects that disposable build for packaging and
rebuilds with both owner and radio options cleared. From the same IDF
environment run `python tools/package-slzb-u.py` after the clean
`u-public` build. It verifies the merge, screens both link maps and
collects notices and the local MG24 build recipe. No key or GBL is needed.
A separate [project signing rehearsal](../firmware/esp32-slzb/README.md#project-signed-u-images)
uses an ephemeral key and verifies the OTA and fresh image in a temporary
directory. Keep that output out of the ordinary release path. The draft
still uses the plain kit until a production signing process is configured.
Run `sh tools/test-compose.sh amd64` (or `arm64`) after packaging on a
matching Docker host as a non-root user. This exercises the extracted
installer, broker accounts and panel in an isolated network namespace.

To rehearse the full draft from main before choosing a release version, run
`gh workflow run linux.yml --ref main -f preview=true`. This creates an
unpublished `preview-<short commit>` draft with the exact commit as its target.
Keep previews unpublished. Ordinary manual runs only test the builds.

Pushing a tag such as `v0.1.0-alpha.1` collects both Linux packages,
`zigbee-fabric-slzb-06mg24u.tar.gz`,
[project and client sources](package-sources.sh) and SHA-256 manifest into
an unpublished prerelease draft. Only the draft job receives write permission.
After the client tests, run `sh tools/package-sources.sh` from the same clean revision
and `(cd build/release && shasum -a 256 *.tar.gz > SHA256SUMS)`.
Check the [release criteria](../docs/development.md#release-checks)
before publishing. Never attach a lab build, stock backup, owner-pinned
image or locally generated MG24 file.

## Integration tests

Run from the repository root. These checks use simulated endpoints.

| Command | What it runs | Prerequisites |
| --- | --- | --- |
| `cargo test --locked --workspace --all-targets --features linux-ap --manifest-path coordinator/Cargo.toml` | [Standalone coordinator](../coordinator/) on public Ziggurat, Linux AP, two zones and restart | Unix, Rust 1.98+, Git |
| `sh tools/test-slzb-kit.sh` | Fresh SLZB kit, public driver and transport host tests | Both debug tools above, `cargo fetch --locked --manifest-path experiments/esp-public/Cargo.toml` |
| `sh tools/test-client.sh` | Adapter, observer, MQTT and TLS frontend tests | Node 24, npm, OpenSSL with `-addext` |
| `node --test tools/test-panel.cjs` | Optional bilingual browser checks after the client tests | Node 24, playwright-core 1.65.1 on NODE_PATH, matching Chromium and WebKit |
| `python3 -B tools/test_ap_registry.py` | AP registry checks on private temporary files | Python 3.11+ |
| `python3 -B -m unittest discover -s integrations/zigbee2mqtt/observer` | Pilot timing summaries | Python 3.11+ |
| `sh tools/test-compat.sh` | [Public driver with pilot APs](../docs/evidence/upstream.md#pilot-ap-compatibility), observer, SLZB codec and [Zigbee2MQTT plug interview and recovery](../docs/evidence/clients.md#managed-plug-and-client-recovery) | Client check first, both Cargo lockfiles cached, Rust 1.98+, Python 3, C17 and mbedTLS |
| `sh tools/test-transfer.sh` | [Stopped pilot to public host](../docs/evidence/lan.md#linux-rehearsal), authenticated UDP, crash and recovery | Client check, both amd64 builds and Docker with amd64 support |
| `sh tools/test-host.sh` | C codec, native coordinator, provisioning CLI, Rust suite and client interoperability | Client check first, C17 compiler, Rust 1.98+, cached Cargo dependencies and mbedTLS |
| `sh tools/build-linux.sh` | Cross-build the server, CLI and distributed test binary for Linux arm64 | cargo-zigbuild, Zig, aarch64-unknown-linux-musl target, cached Cargo dependencies, Python 3 |
| `sh tools/test-linux.sh 64` | Three distributed simulations and [authenticated APs](multi-ap.cjs) in disposable containers | Client check, Linux build and Docker with arm64 support |
| `sh tools/build-linux.sh --amd64` | Static release binaries for an x86-64 Linux guest | cargo-zigbuild, Zig, x86_64-unknown-linux-musl, cached Cargo dependencies |
| `sh tools/test-linux.sh --amd64 1` | [Single-AP coordinator handover](../docs/evidence/handover.md) with a synthetic stopped PAN | Client check, amd64 build and Docker with amd64 support |
| `sh tools/test-linux.sh --amd64 8 8 32` | [Service startup](../integrations/systemd/README.md), crash recovery, group commands and repeated report bursts | Client check, amd64 build and Docker with amd64 support |
| `sh tools/test-linux.sh --amd64 --pressure 2 64 4 4` | [64 APs, 256 addresses](../docs/evidence/load.md#guest-resource-limits), concurrent disk sync, two CPUs and 384 MiB | Same, with cgroup v2 |
| `sh tools/test-linux.sh --amd64 --standalone --pressure 2 2 3 4` | [Standalone coordinator](../docs/evidence/load.md#standalone-coordinator-load), two simulated APs, six addresses, four rounds and crash recovery | Staged client, Docker with cgroup v2 and the release build below |

The client runner replaces dependencies only under `build/zigbee2mqtt/`.
Use `npm_config_offline=true` with a prepared npm cache. The host and
Linux builds use Cargo's offline mode. Populate the lockfile cache with
`cargo fetch --locked` first. For the C peer, export `MBEDTLS_INCLUDE`
as the directory containing `mbedtls/` and `MBEDCRYPTO_LIB` as the full
path to the matching static `libmbedcrypto.a`.

To include [encrypted archives](../docs/evidence/counter-status.md#standalone-coordinator)
and [new AP issuance](../docs/evidence/issuance.md), build both workspaces
above and use OpenSSL 3 or later.

```sh
cargo build --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator
FABRIC_LINUX_AP="$PWD/coordinator/target/debug/fabric-coordinator" \
FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator" \
FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision" \
python3 -B tools/test_ap_registry.py -v
```

Docker may need to pull the image pinned in [test-linux.sh](test-linux.sh).
The containers use loopback only. The number selects the simulated AP
workload. One selects the handover rehearsal. Three or more cover
growth and rejection scenarios.
For the standalone host build the matching target before running the load test.

```sh
cargo-zigbuild build --offline --locked --release --target x86_64-unknown-linux-musl \
  --manifest-path coordinator/Cargo.toml -p fabric-coordinator --features linux-ap
sh tools/test-linux.sh --amd64 --standalone --pressure 2 2 3 4
```

For arm64 use `aarch64-unknown-linux-musl` and omit `--amd64`. The
`--standalone` path initializes a fresh private test PAN, supplies at
least two fixed loopback APs and requires a positive device count per AP.
It checks local endpoint discovery, starts the staged Zigbee2MQTT client
with an empty database and kills the coordinator while the bridge is
online. After restart it checks replay rejection, fresh AP probes and
[client reattachment](../docs/evidence/clients.md#fresh-database-and-crash-recovery). Use the
separate transfer test for LAN ownership and dynamic inventory.
Under pressure, inspect both `timeouts` (three expired attempts) and
`acks_over_150_ms` (ACKs observed after 150 ms). Late callbacks can make
the counts differ. When a report or ACK is missing, the harness counts
[late arrivals](../docs/evidence/load.md#late-arrivals) for two more
seconds and still fails the run. Compare the writer's `sync_wait` with
event loop delay and repeat separately from disk-intensive builds.
See the [repeat runs](../docs/evidence/load.md#grouped-replay-writes)
before extrapolating to a larger installation.

Add a second argument for synthetic device addresses per AP. For example,
`sh tools/test-linux.sh 64 4` checks 256 reports and repeats with one
busy AP. See [workload and limits](../docs/evidence/load.md).
An optional third number repeats the two passes up to 127 times.
Repeated tests run the coordinator on a disposable Docker volume.
The amd64 release programs are in `target/x86_64-unknown-linux-musl/release/`.

See [tested versions and results](../docs/evidence/monorepo.md). Keep machine paths
and site automation in ignored `.local/`.
