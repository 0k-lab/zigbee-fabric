# Fabric on public Ziggurat

**Simulated runtime behavior, 2026-12-14.** One software coordinator
ran two isolated zones using the public [zigpy/ziggurat driver at
86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates).
The [trial](../../research/upstream/public.rs) builds Fabric as an external
Cargo package. Only disposable copies of the Fabric PHY and simulated
radio receive the [API port](../../research/upstream/fabric.patch).
A final comparison checks all exported upstream files against Git.

## Source history

The shipped tree descends from [t3hk0d3's ZLOE branch at e961a37](https://github.com/t3hk0d3/ziggurat/tree/e961a37f30ef062154e1f77a2ac66375c1542887).
Its common ancestor with the public driver tested here is `7dbd47e`.
The old [rotation experiment](monorepo.md#external-rotation-experiment)
used local `c1cb525`, ten Fabric commits after `e961a37`. They already
included the snapshot codec, router commissioning and ESP work.
Rotation against public Ziggurat remains unverified.

Comparing paths and Git blob IDs from `git ls-tree -r REV crates` for
`*.rs` including tests, Fabric `a895bf7` has 65 identical, 33 changed,
23 added and zero deleted files relative to `e961a37`. The public driver
has since separated joining, the Trust Center, storage and simulation.
ZLOE remains a dependency to supply on the Fabric side.

## What ran

One PAN, one Trust Center, two pre-provisioned APs, one freshly joining
router per AP. Each router could hear only its own AP. The coordinator
had no RF edges and its simulated backend transmitted zero frames.
The real ZLS2 code used independent synthetic keys, temporary replay
state and UDP loopback. APs used single-peer mode. Linux AP pinning,
ESP firmware, real Ethernet, sleepy children and clients were outside
this trial.

- The Trust Center reported the expected parent for each join. Each
  joiner negotiated a unique Trust Center link key.
- The trial checks both APS acknowledgement and actual payload receipt.
  Tags 10–41 cover bidirectional AP and child traffic with the coordinator.
  Tags 48 and 49 cross zones. Removing AP 2 from the registry left AP 3
  delivering. Re-enrolling AP 2 restored traffic through it (50 and 51).
- A planned stack restart retained both keys and advanced NWK and APS
  security counters from (57, 8) to (4097, 4096) in the first clean run.
  Both zones exchanged messages again (60–71). The same process kept
  MemoryNvram and the transport alive. This gives no power-loss guarantee.

## Failures and limits

1. The default no-op reset timed out after five attempts. The test backend
   emits the event required by `ZigbeeStack::reset_radio`. A host without
   hardware needs a virtual reset source. The test exercises one receiver
   per node. Public `RadioPhy` also requires fan-out to concurrent listeners.
2. With no local application endpoint, key exchange failed with
   `NoNodeDescriptor`. Registering an endpoint lets Ziggurat serve ZDP
   without an attached client.
3. After rapid restart, an APS acknowledgement waited for a missing
   route and route discovery hit duplicate requests. Waiting for both
   AP links alone also failed. The public driver accepts `Persisted::Route`
   but `zigbee_stack/nvram.rs::row_value` excludes routes from automatic
   storage. Saving active routes in Fabric and restoring them before
   start passed four of five immediate restarts. One timed out before
   receipt of tag 71. The cause remains open. The planned test waits
   the upstream nine-second APS duplicate interval while stopped. All five
   planned runs passed, including a fresh GitHub fetch. Test
   stale routes, address reuse and fast restart separately.
4. A joining router issued a 180-second permit broadcast. In
   `zigbee_stack/zdp.rs::handle_mgmt_permit_joining_req` non-TC routers
   can reopen local association. Verify that Fabric can restrict these
   windows and that a closed Trust Center rejects new admissions.

## Security before migration

**Source-level verified capability.** At the public pin, `Ziggurat::new`
accepts a storage factory. NWK allocation waits for a committed block.
The APS allocator in `ziggurat-zigbee/src/aps/security.rs` calls
`take_unreserved` on exhaustion. Upstream's own
`test_exhausted_reservation_is_overrun` exercises this path.
A stalled writer followed by a crash could therefore invalidate the
[existing counter guarantee](recovery.md#bounded-coordinator-restarts).
Require a hard stop or backpressure before APS encryption.

`NwkSecurity::note_inbound_frame_counter` can record a sender, but the
incoming table is private and has no iterator or corresponding
`Persisted` row. Require a way to save and recover replay state.
Test the separate eight-bit APS sequence, which starts randomly.
Keep the current stack until both security boundaries hold under fault
injection and the existing firmware, rotation and client checks pass.

## Reproduce

Darwin 27.2 arm64, Rust 1.100.1, Git and the cached host dependencies
from [the build guide](../../tools/README.md). From the Fabric root,
use a Git checkout containing the pinned revision. The script runs
offline and writes under an isolated directory in `build/`.

```sh
mkdir -p build
src=$(mktemp -d "$PWD/build/ziggurat.XXXXXX")
git init -q "$src"
git -C "$src" fetch --depth 1 https://github.com/zigpy/ziggurat.git 86662bd97e0c3bee7b78306281dbdbe928edd01b
sh research/upstream/check.sh "$src"
```

For a repeat, enter the printed workspace's `probe/` and run
`TMPDIR=$(mktemp -d "$PWD/../state.XXXXXX") cargo test --offline --locked --test public -- --nocapture`.
For the immediate restart variant omit the sleep in the temporary
`tests/public.rs`. For upstream controls run these commands in the
exported `dev/` after the comparison, with the upstream dependencies cached.

```sh
cargo test --offline --locked -p ziggurat-sim --test joins
cargo test --offline --locked -p ziggurat-zigbee --lib reservation
```

The upstream controls passed one 30-router test and eight reservation
tests. Local logs are in `build/compat.9X72Nx/` (run, reset, trace,
ready, join, reservation, recipe3 and fresh), `build/upstream.eoV78Z/route*.log`
and `build/upstream.jqKesy/planned*.log`. All inputs were synthetic.
