# Issuing an AP after transfer

**Source and host simulation, 2026-12-15.** Fabric `8bcfe6656a10` plus
these changes. The [provisioner](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
takes the directory, configuration and inventory locks before issuing
an AP on a stopped [transferred PAN](lan.md#physical-transfer). Its
`--importer` must be a trusted build of the standalone coordinator.
[check-issue](../../coordinator/src/store/transfer/inspect.rs) verifies
the current state and checks address conflicts. It returns the NWK
update ID and transmit power. The provisioner checks the sealed source
and [permanent reservations](../../crates/ziggurat-server/src/hub_ap.rs)
for earlier conflicts. This path requires the original PAN key at
sequence zero and standard Trust Center link key without a seed.

From the repository root on macOS 27.2.1 arm64 with Rust/Cargo 1.100.1,
Python 3.15.2, OpenSSL 4.1.1 and both dependency caches populated, run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo test --offline --locked -p ziggurat-server --bin zloe-provision
cargo build --offline --locked -p ziggurat-server --bin zloe-provision
cargo build --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator
export FABRIC_IMPORTER="$PWD/coordinator/target/debug/fabric-coordinator"
export FABRIC_PROVISIONER="$PWD/target/debug/zloe-provision"
python3 -B tools/test_ap_registry.py -v Registry.test_issue_after_transfer
```

All six Rust tests passed. The [CLI exercise](../../tools/test_ap_registry.py)
refused an active owner lock, bad transfer seal and an address taken
after transfer. It issued and enrolled a third synthetic AP without
changing `pan.state` or recreating `coordinator.snapshot`. The encrypted
archive contained only `linux.state` from the new kit. Local logs are
`build/issue-tests.log` and `build/issue-registry.log`. This test never
starts a radio and cannot establish that an offline device has vacated
an address. Confirm addresses independently before issuance.
