# ADR 0011 — Enrolling Ethernet access points

**Proposed, 2026-12-15.** A [Linux coordinator](0009-coordinator-placement.md)
owns one PAN and Trust Center. Add APs independently by capability up to
the available addresses, table space and host resources. Installation
and recovery stay board-specific. Automatic setup requires new firmware
or a compatible AP service. The [ESP router](../../firmware/esp32-slzb/README.md)
and [Linux AP](../evidence/linux-ap.md) currently need prior provisioning.

## Finding and proving an AP

During a short locally opened setup window, advertise a separate
`_zbf-setup._tcp` service on the selected Ethernet link with a random
setup ID, protocol version and port. Treat every advertisement as
untrusted. A manually entered private address follows the same checks.
Keep [managed ZLS2](../../crates/ziggurat-phy-zloe/src/lib.rs) on its
own UDP socket. Discovery cannot add peers or open Zigbee joining.

The installer obtains the setup ID, AP public key digest and a random
single-use 256-bit secret privately from a trusted console or QR code.
The coordinator verifies the AP key pin in TLS 1.3 before proving
knowledge of the secret. On the same connection the AP verifies that the
coordinator holds the client certificate key. Atomically consume the
secret and persist the coordinator pin and transaction ID. Disable
early data, redirects and plaintext fallback. Limit attempts and close
the window on expiry or reboot. A prior binding survives a reboot.
This establishes possession without attesting the manufacturer.

## One transaction per AP

Persist the AP pin, a random transaction ID and expected inventory
revision on the host before claiming the AP. Serialize allocation with
ordinary joins and key changes. Require a fresh revision for each
inventory mutation.

| Phase | Evidence required |
| --- | --- |
| `candidate` | A setup endpoint is known. No inventory rights. |
| `verified` | Mutual proof succeeded. Check firmware, radio, durable storage and transport support. Confirm hardware and working EUIs and any alias with the operator. |
| `reserved` | Operator approved. Check current devices, children, replay state and prior reservations. Stop on unresolved offline conflicts or exhausted capacity. Durably reserve unique EUI, NWK address, sender identity and transport key. |
| `staged` | AP authenticated the configuration, saved it durably and acknowledged the same transaction and configuration digest. Keep RF disabled. |
| `enrolled` | Host committed the inventory and confirmed reload. Send the activation decision over the pinned connection. |
| `online` | Authenticated ZLS2 traffic confirmed both directions. Verify a standard device separately to prove RF coverage. |

For a lost reply, reconnect with both pins and query the durable
transaction on each side. Replay an identical request by returning its
saved outcome. Enter `needs_review` on conflicting material or missing
durable state. Never recreate a spent kit or reset counters. The current
`0x7d` inventory confirms only EUI and NWK membership. A timeout leaves
membership unchanged.

For `revoked`, remove the transport peer and permanently retire its
identity and reservations. A replacement gets fresh identifiers and
credentials. A lost AP may retain the PAN key and requires a key change.
Expose only opaque IDs, phase, timestamps, expiry, revision and failure
reason to [observers](0012-fabric-panel.md). Keep secrets and setup
payloads out of advertisements, logs and telemetry.

## Implementation boundary and checks

Today the [issuer](../evidence/issuance.md) needs a stopped owner on a
transferred PAN and supports the original sequence-zero key and standard
Trust Center link key. The [registry](../operations.md#ap-registry)
can reload previously issued peers live. Removing a row alone still
permits re-enrollment. Live allocation, permanent retirement, the setup
service and the transaction protocol above remain open.

**Host simulation, 2026-12-15.** Base `3fbb165` plus these changes,
Darwin arm64, Rust/Cargo 1.100.1, both dependency caches populated.
From the repository root run

```sh
export ZIGGURAT_GIT_VERSION=path1 SOURCE_DATE_EPOCH=1797120000
cargo test --offline --locked -p ziggurat-phy-zloe --test loopback managed_
cargo test --offline --locked -p ziggurat-server --bin zloe-provision tests::incremental_provisioning_preserves_network_and_reserves_each_eui_once -- --exact
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --bin fabric-coordinator lan::
cargo test --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-transport managed_checks_binding_before_ack_and_delivery
```

Eight tests passed (`build/ap-enrollment-checks.log` locally). The
[loopback tests](../../crates/ziggurat-phy-zloe/tests/loopback.rs)
reject discovery in managed mode and exercise live membership and
recovery. The [issuance test](../../crates/ziggurat-server/src/bin/zloe-provision.rs)
keeps both identifiers spent after kit loss and accepts a fresh pair.
Standalone tests check inventory and transport bindings. The later
[TLS simulation](../evidence/enrollment.md) covers expired and replayed
proofs, redirected discovery, lost replies and replacement. Still test
power loss at each transition, TLS resource use and replacement under
traffic on each supported board.
