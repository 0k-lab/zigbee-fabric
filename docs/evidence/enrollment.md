# AP enrollment simulation

**Host simulation, 2026-12-15.** The [transaction model](../../crates/ziggurat-phy-zloe/tests/enrollment.rs)
exercises [ADR 0011](../adr/0011-ap-enrollment.md) through the decision
to admit a peer. All six tests passed. No sockets or radios were opened.

| Scenario | Observation |
| --- | --- |
| Redirected discovery and wrong client | Rejected a different AP with a valid certificate for the same name, a changed client key, a proof from another connection, a wrong secret and reuse after a successful claim. |
| Setup window | Expiry at 60 simulated seconds, three failed attempts and restart each closed the window. These are test parameters. |
| Lost replies | After claim, stage and commit, a fresh TLS connection recovered the same transaction. One reservation and one commit produced revision 2. Missing host or AP material required review. |
| Invalid kit | Both sides rejected invalid EUIs, reserved addresses, invalid sender domains and a zero transport key before changing state. See the [standalone registry](../../coordinator/src/lan.rs). |
| Stage receipt | A receipt for another transaction or kit failed. Staging alone left admission closed. |
| Lost AP | A stale removal failed. Retirement survived a simulated restart. Reusing any one of EUI, NWK, sender or transport key failed. A fresh replacement succeeded and the second peer retained its record and admission throughout. |

The [TLS fixture](../../crates/ziggurat-phy-zloe/tests/enrollment/tls.rs)
exchanges real TLS 1.3 handshake records in memory. It uses a synthetic
CA and the [existing proof functions](../../crates/ziggurat-phy-zloe/src/security.rs).
Both peers check public key pins. The claim proves knowledge of two
independent 128-bit codes combined into one secret. Its HMAC binds the
proof to a TLS exporter with the transaction ID as context. This tests
a variant of the proposed secret exchange. The fixture assumes a known
test CA and does not establish first contact between independent vendors.

Subsequent calls model authenticated requests directly. Restart discards
the setup window and retains in-memory records. Missing records are
injected separately. The model assumes atomic storage and operator-approved
kits. It does not implement a discovery service, wire format, durable
journal, active PAN allocation, reload or authenticated ZLS2 traffic.
Test torn writes, actual power loss, replacement under traffic and RF
delivery separately. Retirement cannot remove a PAN key from a lost AP.

## Reproduce

Base `124be7de60b0` plus these changes, Darwin arm64, Rust/Cargo 1.100.1,
locked dependency cache populated. From the repository root run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo test --offline --locked -p ziggurat-phy-zloe --test enrollment
```

Local log `build/ap-enrollment-sim.log` ends with
`6 passed; 0 failed; 0 ignored`.
