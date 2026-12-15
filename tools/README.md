# Build and test

## Build the coordinator

Start with the [hardware-free test](../README.md#try-it-without-hardware).
Build both workspaces from the repository root.

```sh
cargo build --locked -p ziggurat-server --bin ziggurat --bin zloe-provision
cargo build --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator
```

- [Fresh lab provisioning](../docs/operations.md#new-lab) and the
  [guest package](../integrations/systemd/README.md) use the original
  `ziggurat` and `zloe-provision`. Debug binaries are in `target/debug/`.
- The [transferred PAN](../docs/operations.md#transferred-pan) runs on
  `coordinator/target/debug/fabric-coordinator`. Pass that binary as
  `--importer` to the registry and provisioning tools. Never restart
  the retired coordinator or reuse its snapshot.

Use [ap-registry.py](../docs/operations.md#ap-registry) for issued APs and
[backup verification](../docs/operations.md#verify-a-transferred-backup).
Site-specific migrations and dashboards stay outside Git.

## Integration tests

Run from the repository root. These checks use simulated endpoints.

| Command | What it runs | Prerequisites |
| --- | --- | --- |
| `cargo test --locked --workspace --all-targets --features linux-ap --manifest-path coordinator/Cargo.toml` | [Standalone coordinator](../coordinator/) on public Ziggurat, Linux AP, two zones and restart | Unix, Rust 1.98+, Git |
| `sh tools/test-client.sh` | Adapter, observer, MQTT and TLS frontend tests | Node 24, npm, OpenSSL with `-addext` |
| `python3 -B tools/test_ap_registry.py` | AP registry checks on private temporary files | Python 3.11+ |
| `python3 -B -m unittest discover -s integrations/zigbee2mqtt/observer` | Pilot timing summaries | Python 3.11+ |
| `sh tools/test-compat.sh` | [Public driver with pilot APs](../docs/evidence/upstream.md#pilot-ap-compatibility), adapter, observer, restart and SLZB codec | Client check first, both Cargo lockfiles cached, Rust 1.98+, Python 3, C17 and mbedTLS |
| `sh tools/test-transfer.sh` | [Stopped pilot to public host](../docs/evidence/lan.md#linux-rehearsal), authenticated UDP, crash and recovery | Client check, both amd64 builds and Docker with amd64 support |
| `sh tools/test-host.sh` | C codec, native coordinator, provisioning CLI, Rust suite and client interoperability | Client check first, C17 compiler, Rust 1.98+, cached Cargo dependencies and mbedTLS |
| `sh tools/build-linux.sh` | Cross-build the server, CLI and distributed test binary for Linux arm64 | cargo-zigbuild, Zig, aarch64-unknown-linux-musl target, cached Cargo dependencies, Python 3 |
| `sh tools/test-linux.sh 64` | Three distributed simulations and [authenticated APs](multi-ap.cjs) in disposable containers | Client check, Linux build and Docker with arm64 support |
| `sh tools/build-linux.sh --amd64` | Static release binaries for an x86-64 Linux guest | cargo-zigbuild, Zig, x86_64-unknown-linux-musl, cached Cargo dependencies |
| `sh tools/test-linux.sh --amd64 1` | [Single-AP coordinator handover](../docs/evidence/handover.md) with a synthetic stopped PAN | Client check, amd64 build and Docker with amd64 support |
| `sh tools/test-linux.sh --amd64 8 8 32` | [Service startup](../integrations/systemd/README.md), crash recovery, group commands and repeated report bursts | Client check, amd64 build and Docker with amd64 support |
| `sh tools/test-linux.sh --amd64 --pressure 2 64 4 4` | [64 APs, 256 addresses](../docs/evidence/load.md#guest-resource-limits), concurrent disk sync, two CPUs and 384 MiB | Same, with cgroup v2 |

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
FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator" \
FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision" \
python3 -B tools/test_ap_registry.py -v
```

Docker may need to pull the image pinned in [test-linux.sh](test-linux.sh).
The containers use loopback only. The number selects the simulated AP
workload. One selects the handover rehearsal. Three or more cover
growth and rejection scenarios.
Add a second argument for synthetic device addresses per AP. For example,
`sh tools/test-linux.sh 64 4` checks 256 reports and repeats with one
busy AP. See [workload and limits](../docs/evidence/load.md).
An optional third number repeats the two passes up to 127 times.
Repeated tests run the coordinator on a disposable Docker volume.
The amd64 release programs are in `target/x86_64-unknown-linux-musl/release/`.

See [tested versions and results](../docs/evidence/monorepo.md). Keep machine paths
and site automation in ignored `.local/`.
