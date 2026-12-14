# Sleepy child movement between APs

2026-12-14, host simulation on Darwin 27.2 arm64, Rust 1.100.1, sources
recorded in `6932605`. From the repository root with the
[host prerequisites](../../tools/README.md), run the normal one-cycle
check or set `ZIGGURAT_STRESS_MOVEMENT=1` for 32 cycles.

```sh
export TMPDIR="$(mktemp -d)"
cargo test --offline --locked -p ziggurat-zigbee --lib nwk::neighbors
ZIGGURAT_STRESS_MOVEMENT=1 cargo test --offline --locked -p ziggurat-sim --test distributed managed_two_zones_join_and_exchange -- --nocapture --test-threads=1
```

The [fixture](../../crates/ziggurat-sim/tests/distributed.rs) removes
AP A from the radio-free coordinator's ZLS2 registry. A mains-powered
router still exchanges APS payloads via B. The sleepy child moves to B,
then back to A after readmission. Its IEEE address, short address and
network key stay fixed with admission closed. Each move checks the new
parent and Trust Center events, an uplink and a polled downlink, then
concurrent ZCL delivery to both devices. The APs use loopback UDP and
durable transport files. The test explicitly selects the child's only
radio link and initiates the secured rejoin. Real scanning, autonomous
parent selection and convergence of the former parent's table remain open.

## Observed result

One 28.23 s run completed 32 withdrawals and readmissions of A, 64
secured moves and 128 concurrent ZCL commands during those moves.
The interval from changing the radio graph through confirmed bidirectional
APS delivery was 149–499 ms, median 201.5 ms, nearest-rank p95 410 ms.
It excludes discovery and outage detection by a physical device. See
`build/scale-move-10.log` and `build/scale-unit.log` locally.

## Findings

- The new parent accepted the secured rejoin but the Trust Center saw
  no event in two runs. [Router joining](../../crates/ziggurat-driver/src/zigbee_stack/joining.rs)
  now reports `StandardDeviceSecuredRejoin` without requesting a key.
- A simulated end device sent router Link Status during startup, route
  refresh and periodic broadcasts. Its parent then treated it as a
  router. [Stack startup](../../crates/ziggurat-driver/src/zigbee_stack.rs)
  now skips these tasks for end devices. The fixture no longer rewrites
  child tables. Router link status and AP aging both use a 400 ms period.
- [Post-boot reconciliation](../../crates/ziggurat-zigbee/src/nwk/neighbors.rs)
  distinguishes restored children from fresh attachments. All 29 neighbor
  tests passed, including an old claim arriving after a secure rejoin.

Earlier stress runs lost downlinks. One trace showed an indirect queue
on the previous AP, a route table entry pointing there and a source
route via the new AP. Another run reclassified the child after startup.
Local logs include `build/scale-rejoin-before-2.log` and
`build/scale-move-{5,7,8,9}.log`. A successful retest cannot rule out
stale routes under different link timing. Repeat with independent RF
zones before assuming seamless mobility.
