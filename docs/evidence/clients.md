# Stock client compatibility

2026-12-14, base `f727fa7`. The pilot [patches dependencies](../../integrations/zigbee2mqtt/stage.cjs)
in a disposable tree. The public [client boundary](../adr/0007-managed-zigbee2mqtt.md)
requires a stock client. A URL selects a transport endpoint. Both ends
must also implement the same protocol and agree on who owns the PAN.

## Zigbee2MQTT

Source review and local adapter selection on Darwin 27.2 arm64, Node
24.13.0. No network connection to a coordinator. The
[HA app v2.14.4-1](https://github.com/zigbee2mqtt/hassio-zigbee2mqtt/blob/v2.14.4-1/zigbee2mqtt/config.json)
restricts its `serial.adapter` option. [Zigbee2MQTT 2.14.4](https://registry.npmjs.org/zigbee2mqtt/2.14.4)
also has an enum and pins [herdsman 11.3.0](https://registry.npmjs.org/zigbee-herdsman/11.3.0).
`Adapter.create` selects compiled-in adapters. No external adapter loader
appeared there or in [11.4.1](https://registry.npmjs.org/zigbee-herdsman/11.4.1).
External device converters run above this layer.

From the repository root, use the [client fixture](../../integrations/zigbee2mqtt/README.md#local-replay)
for supporting dependencies. Extract the unmodified factory and schema
from the npm archives into a separate directory.

```sh
mkdir -p build/consumer-review/herdsman
cd build/consumer-review
for p in zigbee-herdsman-11.3.0 zigbee2mqtt-2.14.4; do
  curl -fsSLo "$p.tgz" "https://registry.npmjs.org/${p%-*}/-/$p.tgz"
done
shasum -a 256 *.tgz
tar -xzf zigbee-herdsman-11.3.0.tgz -C herdsman package/dist package/package.json
tar -xOf zigbee2mqtt-2.14.4.tgz package/dist/util/settings.schema.json > zigbee2mqtt-2.14.4-settings.schema.json
NODE_PATH="$PWD/../zigbee2mqtt/node_modules" node <<'JS'
const assert = require("node:assert/strict");
const {Adapter} = require("./herdsman/package/dist/adapter/adapter.js");
const {findTcpAdapter} = require("./herdsman/package/dist/adapter/adapterDiscovery.js");
const schema = require("./zigbee2mqtt-2.14.4-settings.schema.json");
const path = "tcp://127.0.0.1:19999";
(async () => {
    assert(!schema.properties.serial.properties.adapter.enum.includes("ziggurat"));
    assert.throws(() => findTcpAdapter(path), /Specify valid/);
    assert.equal(findTcpAdapter(path, "ember").adapter, "ember");
    await assert.rejects(Adapter.create({}, {path,adapter:"ziggurat"}, null, {}), /does not exist/);
    console.log("Stock schema + TCP adapter selection OK");
})();
JS
```

Observed `Stock schema + TCP adapter selection OK`. Archive SHA-256 values
were `46aa445e4cea3830fab38ddf967e50aa2069e9bb7fa2a470772f132d60a53ede`
for herdsman and `9f47b4c6d3c2164578260a5a34af4b6d3a7c13d566a3eec3be560936eaefc102`
for Zigbee2MQTT.

Protocol reuse needs a separate feasibility test. In 11.3.0
`ember/adapter/emberAdapter.js` compares an exported network key and can
leave or form a network. `z-stack/adapter/manager.js` checks stored keys
and can recommission. `zoh/adapter/zohAdapter.js` creates a host stack
driving an RCP. None is a transparent transport for a running Fabric PAN.

## ZHA

Source review only. [HA Core 2026.12.0](https://github.com/home-assistant/core/blob/2026.12.0/homeassistant/components/zha/manifest.json)
pins [ZHA 2.5.2](https://pypi.org/project/zha/2.5.2/). Its wheel lists
`RadioType.ziggurat` in `zha/application/const.py` and depends on
[zigpy-ziggurat 1.3.0](https://pypi.org/project/zigpy-ziggurat/1.3.0/).
In `zigpy_ziggurat/zigbee/application.py`, `connect` sends a soft reset.
`start_network` loads and writes network state. The [managed request
filter](../../crates/ziggurat-server/src/main.rs) rejects Reset,
GetNetworkInfo and Configure. Investigate an upstream attach mode that
preserves server ownership before testing against an isolated PAN.

## Staged adapter names

2026-12-14, base `d691eb4` with the adapter changes. On Darwin 27.2 arm64,
Node 24.13.0, run `sh tools/test-client.sh` from the repository root
with the [client prerequisites](../../integrations/zigbee2mqtt/README.md#local-replay).
The disposable patched Zigbee2MQTT 2.14.3 and herdsman 11.2.0 tree accepted
both `fabric` and `ziggurat`. The two names attached to the same synthetic
coordinator identity. Managed frontend fixtures used `fabric` and legacy
ones retained `ziggurat`. All 35 client and five frontend tests passed
(`build/fabric-adapter.log`). No stock package or live installation changed.

## Fresh database and crash recovery

**Host simulation, 2026-12-16.** Fabric `2429345` with the changes here.
These trials use the [staged client](../../integrations/zigbee2mqtt/stage.cjs),
Zigbee2MQTT 2.14.3, herdsman 11.2.0 and an isolated Aedes 0.51.3 broker.
Stock support is still open.

**Fresh attachment.** With an empty interview database, the standalone
host rejected the client's first local ZDO discovery request with
`Ziggurat command 48 status 1` (`build/recover-arm.log`).
[Herdsman startup](https://registry.npmjs.org/zigbee-herdsman/-/zigbee-herdsman-11.2.0.tgz)
in `dist/controller/controller.js`, lines 182–193, calls
`updateActiveEndpoints` and `updateSimpleDescriptor` only if the
coordinator record is missing. The former standalone implementation
handled only two-byte table requests locally. This explains why a host
with a populated database could start.

The [local responder](../../coordinator/src/client/local.rs) now answers
only exact Active_EP and Simple_Desc requests for address zero in
addition to the existing table reads. It uses the pinned driver's
[descriptor implementations](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/zdp/descriptors.rs#L345-L416)
and its registered endpoints. The response and handoff confirmation
are private to the requesting socket. The [Linux test](../../tools/multi-ap.cjs)
verified endpoint 1, profile 260, device 8, both empty cluster lists,
invalid and inactive endpoint statuses, and rejection of truncated,
extended and foreign-address requests. An early assertion confused
`INVALID_EP` (0x82) with `NOT_ACTIVE` (0x83). Both pinned stacks agree
on the distinction. All cited sources checked on 2026-12-16.

**Two independent failures.** The [MQTT test](../../integrations/zigbee2mqtt/tests/mqtt.test.cjs)
starts real client processes with temporary databases.

- On the synthetic device fixture, a TS011F joined and completed its
  interview. After a clean client restart, the fixture applied an On
  command and withheld every response. The test killed Zigbee2MQTT
  with SIGKILL. The broker published offline. A new client retained
  the interview and a fresh MQTT read returned On. No second OnOff
  command or repeat node/simple descriptor interview was observed.
  The read was explicitly requested by the test. A first harness
  version checked the last will too early (`build/recover-mqtt.log`).
- On the standalone Rust host, Zigbee2MQTT was online when the test
  killed the coordinator with SIGKILL. Zigbee2MQTT exited with code 2
  and the broker reported offline, matching the disconnect handler in
  [2.14.3](https://registry.npmjs.org/zigbee2mqtt/-/zigbee2mqtt-2.14.3.tgz),
  `dist/controller.js`, lines 149–152. The harness restarted the host,
  checked the AP inventory, rejected an old ZLS2 datagram and probed
  both APs. A new client using the same database published online with
  the original coordinator IEEE, PAN, extended PAN and channel. Admission
  stayed closed and bridge info omitted the network key. The test
  harness acted as supervisor and started a fresh process. The six synthetic
  report sources exercised the adapter before the crash. They did not
  undergo a real RF interview.

### Reproduce the client recovery trials

Use the [offline caches and cross-build prerequisites](load.md#reproduce-the-standalone-comparison)
on Darwin 27.3.0 arm64. From the root run the following separately.

```sh
npm_config_offline=true sh tools/test-client.sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
sh tools/test-host.sh
sh tools/test-compat.sh
for target in aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
  cargo-zigbuild build --offline --locked --release --target "$target" \
    --manifest-path coordinator/Cargo.toml -p fabric-coordinator --features linux-ap
done
sh tools/test-linux.sh --standalone --pressure 2 2 3 4
sh tools/test-linux.sh --amd64 --standalone --pressure 2 2 3 4
```

The Docker runs used the pinned Node 26.13.0 image on Linux 7.2.12
with networking disabled. Both passed 36/36 reports with no retries,
followed by the bridge recovery. Host restart through the last AP
probe took 9.375 s on arm64 and 9.430 s on emulated amd64, including
the nine-second duplicate guard. The timing excludes client relaunch.

| Updated release | SHA-256 |
| --- | --- |
| arm64 | `adf0579cd9ba7bd92d37dcfcfaa1463c2c18acd8275b75653724c64da1d10fb8` |
| amd64 | `196218827326015f70a4b7c3d715e985b0e0b23ca18d7c3fc7e2dde8b9bfd283` |

The pinned Docker image's Node version is outside the supported range
of this Zigbee2MQTT release. Repeat with the [installer Node 24.24.0
binary](install.md) as `NODE_LINUX_X64` and a glibc base image. Alpine
lacks the required loader. From the repository root, run twice.

```sh
sed -e 's|^image=node@.*|image=python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7|' \
    -e 's|    -w /app |    -v "$NODE_LINUX_X64:/usr/local/bin/node:ro" -w /app |' \
    tools/test-linux.sh >build/test-resume-node24.sh
sh build/test-resume-node24.sh --amd64 --standalone --pressure 2 2 3 4
```

One initial run overlapping the host's Rust tests failed before the
bridge started. Five of six payloads arrived, all six exhausted retries
and the competing writer's median sync took 52.31 ms. Both separate
runs passed 36/36 with zero retries. Recovery through the AP probes
took 9.393 and 9.415 s. This does not determine the cause of the outlier.

On Darwin with Node 24.13.0, 43 client and five frontend checks passed.
The coordinator suite first hit `WouldBlock` reopening the test directory
in `store::tests::route_hints_are_consumed_once_and_source_routes_survive`.
All 30 isolated repetitions of that exact test and the full repeat
(80 tests) passed without changing the lock. The separate two-stack
compatibility test passed. The first root suite timed out waiting for
a tunneled key in `managed_two_zones_join_and_exchange` while other
tests were running. The separate repeat passed all 380 tests, including
all six distributed simulations, at the original timeout. The cause of
both intermittent test failures remains unknown.

Local logs under `build/z2m-resume-` have suffixes `client`, `arm`,
`xbuild`, `amd64`, `guest24{,a,b}`, `coordinator`, `routes`,
`coordinator-repeat`, `host`, `host-repeat` and `compat` followed by
`.log`. For the isolated route checks, use the coordinator test executable
printed by Cargo with `--exact` and the test name above.

## Managed plug and client recovery

2026-12-16, Darwin 27.3.0 arm64, working tree on `2429345`, locked
public [Ziggurat](https://github.com/zigpy/ziggurat/tree/86662bd)
`86662bd`, Rust 1.100.1, Node 24.13.0, Aedes 0.51.3, Zigbee2MQTT
2.14.3 and herdsman 11.2.0 with the staged adapter. Use the first
four [reproduction commands](#reproduce-the-client-recovery-trials).
The last runs the [managed plug](../../coordinator/src/tests/plug.rs)
in a separate process with the [MQTT test](../../integrations/zigbee2mqtt/tests/mqtt.test.cjs).

The standalone coordinator talks authenticated ZLS2 over loopback UDP
to one router. Only that router hears the simulated plug. The device
implements Basic and OnOff and advertises `lumi.plug` for converter
selection. This exercises the client and public stack with synthetic
keys. It does not validate a vendor's firmware or real RF timing.

- A fresh client opened admission over MQTT for 60 seconds. The AP
  received permission, the plug joined through it, and Zigbee2MQTT
  emitted a successful interview and supported device entry. The test
  closed admission and verified individual link keys at both ends.
- An MQTT On command and read returned On. The independent relay
  state was On. The plug then switched itself Off and sent an unsolicited
  attribute report. APS delivery and MQTT Off were both required.
- Only Zigbee2MQTT received SIGKILL. The broker published offline.
  A new client on the same database verified PAN identity and closed
  admission, read Off with state caching disabled and set and read On.
  No second interview event occurred. Rust checked final relay state
  and closed AP admission.

An early ten-second discovery check expired before herdsman's retry.
The TS011F converter also requested binding beyond the minimal test
device. The new test allows 30 seconds for initial interview and uses
the simpler model. Other interview checks and RF deadlines are unchanged.
See `build/reliability-dec16/{plug-a,debug-a,plug-b,plug-c,compat}.log`.

The earlier intermittent failures have separate follow-ups for
[directory locks](recovery.md#directory-lock-lifetime),
[key delivery](scale.md#readiness-and-return-path) and
[storage pressure](load.md#overlapping-storage-activity).

The final sequential checks passed 43 client and five frontend tests,
81 coordinator workspace tests and 380 root workspace tests. Both
explicit compatibility cases passed, including the plug trial in
16.24 s. Logs in the same directory are `client.log`, `coordinator.log`,
`host.log` and `compat.log`. Count parent test results once. The
coordinator suite also prints child process results.

## General ZCL transport

**Host simulation, 2026-12-25 UTC.** Fabric `2429345` plus the working
changes, Darwin 27.3 arm64, Rust 1.100.1 and Node 24.13.0. The
[coordinator](../../coordinator/Cargo.toml) uses public Ziggurat
`86662bd`. The [pinned client](../../integrations/zigbee2mqtt/package-lock.json)
uses Zigbee2MQTT 2.14.3, zigbee-herdsman 11.2.0 and converters 26.125.0.
The [general mode](../../integrations/zigbee2mqtt/README.md#general-zcl-commands)
delegates command encoding to Herdsman. It requires an explicit agreement
between the two loopback processes. The observer retains its read-only
policy.

- [Adapter checks](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
  covered a window covering target of 63%, a custom cluster, a manufacturer
  attribute write, server replies, group toggle, binding, address lookup
  and device leave. The write ignored mismatched manufacturer, profile,
  transaction and endpoint. A failed broadcast confirmation rejected the
  send without a second request. Channel 20 succeeded with a matching pin.
  An unacknowledged mode, mismatched PAN, invalid channel and AP targets
  failed closed.
- The [TLS frontend](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
  drove the real converter against a simulated 5110.40 lamp. Group
  `brightness_step: 20` reached the adapter as a Level Control Step with
  size 20. The existing lighting and relay tests kept their restrictions.
- The [two-AP fixture](../../integrations/zigbee2mqtt/tests/fabric-client.cjs)
  ran the standalone Rust coordinator with a general client and a separate
  observer connection. The client received final confirmations for group
  and broadcast Identify. The observer connection did not negotiate general
  ZCL. Each simulated child acknowledged its unicast. The separate MQTT
  recovery case used the earlier pilot policy.

Reproduce from the checkout root with [cached dependencies and mbedTLS](../../tools/README.md#integration-tests).
Use synthetic credentials and the disposable client install.

```sh
npm_config_offline=true sh tools/test-client.sh
cargo build --offline --locked --manifest-path coordinator/Cargo.toml -p fabric-coordinator
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
sh tools/test-compat.sh
```

48 client tests, six frontend tests and 82 coordinator workspace tests
passed. The two ignored compatibility cases ran separately. See local
`build/zcl-{client,build,server,compat}.log`. A final broadcast confirmation
covers the stack's send result only. Physical device coverage, stock
client integration and field deployment remain unverified.

## Dependency review on 2026-12-26

**Registry and source review, local replay.** Darwin arm64, Node 24.13.0,
Rust 1.100.1, Fabric `2429345` with the general ZCL changes above.
This review preceded the [upgrade](#december-26-dependency-upgrade). The following comparisons
used disposable directories under `build/deps-dec26` and public metadata
retrieved December 26.

- The [Ziggurat comparison](https://github.com/zigpy/ziggurat/compare/86662bd97e0c3bee7b78306281dbdbe928edd01b...b7a6a29ad9302656bb87799337292cdaabf49e76)
  contains one commit changing only `crates/ziggurat-runtime/src/sync/tests.rs`
  for Clippy. The [abstract-bits branch](https://github.com/puddly/abstract-bits/tree/puddly/signed-integers)
  still points at `1f67dd9`.
- The npm runtime audit flagged [ws 8.22.0](https://github.com/advisories/GHSA-37g9-w4hg-h9qr).
  Replacing only that package with 8.23.4 cleared the runtime audit.
  All 48 client and six frontend tests passed. The full audit also
  flags the development broker [Aedes](https://github.com/advisories/GHSA-xxqp-5qx8-gj5q)
  and its [uuid](https://github.com/advisories/GHSA-w5hq-g745-h8pq) dependency chain.
- [Zigbee2MQTT 2.14.4](https://registry.npmjs.org/zigbee2mqtt/2.14.4)
  pins herdsman 11.3.0 and converters 26.139.0. Six of eight file digests
  in [stage.cjs](../../integrations/zigbee2mqtt/stage.cjs) changed.
  Staging stopped at `adapter.js`. Review the patches before changing pins.
  Herdsman's [validator change](https://github.com/Koenkk/zigbee-herdsman/commit/75e47feee0c7cdd5e84b8f364d574b215d7d094e)
  requires `matcher.frameType`. Our [waitFor](../../integrations/zigbee2mqtt/ziggurat.cjs)
  checks the frame type separately but omits it from that object. A matching
  Read Attributes Response returned false in 11.3.0 and true when the matcher
  included `frameType: 0`. The [11.4.2 adapter](https://registry.npmjs.org/zigbee-herdsman/11.4.2)
  retains this requirement and still lacks a built-in Fabric entry.
- Comparing lockfile versions with the [RustSec snapshot](https://github.com/RustSec/advisory-db/tree/bc59f0e1a3b483937cc168f612e1fee83e0216ec/crates)
  identified [ctutils 0.4.2](https://rustsec.org/advisories/RUSTSEC-2026-0385.html),
  [heapless 0.9.3](https://rustsec.org/advisories/RUSTSEC-2026-0576.html)
  and [Tokio 1.53.1](https://rustsec.org/advisories/RUSTSEC-2026-0386.html)
  in the coordinator's normal dependency tree. Review updates to at least
  0.4.4, 0.9.4 and 1.53.3 respectively. This comparison establishes version
  overlap only. Reachability on deployed targets remains unknown.

To reproduce the **pre-upgrade** comparison, use the original client files
from before the upgrade and the [client prerequisites](../../tools/README.md#integration-tests).
Run from the repository root. The second staging command should stop at
the old digest check.

```sh
npm audit --package-lock-only --omit=dev --prefix integrations/zigbee2mqtt
for name in ctutils heapless tokio; do
  cargo tree --offline --locked --manifest-path coordinator/Cargo.toml --edges normal,build -i "$name"
done
trial=$(mktemp -d)
mkdir -p "$trial/integrations" "$trial/tools"
cp -R integrations/zigbee2mqtt "$trial/integrations/"
cp tools/test-client.sh "$trial/tools/"
(
  cd "$trial"
  npm install --ignore-scripts --package-lock-only --save-exact --prefix integrations/zigbee2mqtt ws@8.23.4
  npm audit --package-lock-only --omit=dev --prefix integrations/zigbee2mqtt
  sh tools/test-client.sh
)
other=$(mktemp -d)
mkdir -p "$other/integrations" "$other/build/zigbee2mqtt"
cp -R integrations/zigbee2mqtt "$other/integrations/"
cp integrations/zigbee2mqtt/package*.json "$other/build/zigbee2mqtt/"
(
  cd "$other"
  npm install --ignore-scripts --save-exact --prefix build/zigbee2mqtt zigbee2mqtt@2.14.4 zigbee-herdsman@11.3.0 ws@8.23.4
  node integrations/zigbee2mqtt/stage.cjs --test
)
```

Saved results include `runtime.json`, `npm-audit.json`, `ws-only/runtime.json`,
`ws-only/client.log`, `z2m/stage.log` and `summary.log`. Audit results may
change as advisories are published.

## December 26 dependency upgrade

2026-12-26, Fabric `2429345` plus local changes, Darwin 27.3 arm64,
Node 24.13.0, npm 11.19.0, Rust 1.100.1 and Xtensa Rust 1.100.0-nightly.
Source review, host simulation and cross-compilation only. The [physical deployment](#december-26-pilot-deployment) followed
these offline checks.

- The [npm lock](../../integrations/zigbee2mqtt/package-lock.json) follows
  Zigbee2MQTT 2.14.4's pins for Herdsman 11.3.0 and converters 26.139.0.
  A clean installation without dev dependencies resolved both callers to
  the same Herdsman file and excluded Aedes. Reviewed all eight staging
  inputs and updated six digests. The adapter passes `frameType` to the
  upstream validator. A response with the wrong frame type must leave
  the request pending.
- With MQTT.js 5.18.1, ws 8.23.4 and the test broker Aedes 2.2.1,
  npm reported zero vulnerabilities in both audits, down from four
  overall and one at runtime. The first plug replay timed out after a
  successful interview. [Aedes 2.2.1](https://registry.npmjs.org/aedes/2.2.1)
  (`lib/client.js`, `dedupe`) suppressed delayed inventory packets with
  earlier counters on a wildcard subscription. The test now subscribes
  explicitly to the retained device list after interview success.
  Reads, relay control, reporting and recovery without a second interview
  passed with the original timeout.
- Updated ctutils to 0.4.9, heapless to 0.9.4 and Tokio to 1.53.4
  where present across five Cargo locks. The [UART wrapper](../../crates/ziggurat-server/src/slot2_uart.rs)
  keeps the registered file private for the lifetime of Tokio's
  `AsyncFd`. A socket pair exercised both directions and close on drop.
  Replacing [chrono](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
  with time 0.3.55 preserved UTC build timestamps (epoch zero gave
  `Jan  1 1970 00:00:00`) and local log timestamps with six fractional
  digits and a numeric offset. Ziggurat remains at `86662bd`.
- Rechecked the RustSec snapshot above against 222 registry crate names.
  For each of 93 matching non-withdrawn advisories, checked locked versions
  against patched and unaffected ranges using Node semver. No affected
  version matched. This was a local version comparison only. It does not
  establish runtime reachability or cover later advisories.

Run from the repository root with the [shared prerequisites](../../tools/README.md),
cached dependencies, registry access for audits and the ESP toolchain for
the last two checks.

```sh
npm audit --ignore-scripts --package-lock-only --prefix integrations/zigbee2mqtt
npm audit --ignore-scripts --package-lock-only --omit=dev --prefix integrations/zigbee2mqtt
sh tools/test-client.sh
sh tools/test-host.sh
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --workspace --all-targets --features linux-ap
sh tools/test-compat.sh
cargo test --offline --locked --manifest-path experiments/esp-public/Cargo.toml --workspace --lib
cargo check --offline --locked --manifest-path crates/ziggurat-ncp-api/Cargo.toml --lib
(
  export RUSTC="$ESP_RUST/bin/rustc" RUSTDOC="$ESP_RUST/bin/rustdoc"
  for dir in crates/ziggurat-ot experiments/esp-public; do
    "$ESP_RUST/bin/cargo" check -Zbuild-std=core,alloc --offline --locked --release \
      --manifest-path "$dir/Cargo.toml" --target xtensa-esp32s3-none-elf --features esp-idf,zloe
  done
)
```

Passed 54 client and frontend tests, 382 root Rust tests (mDNS discovery
excluded by the host script), 83 coordinator tests, both separate
compatibility scenarios and 31 ESP host tests. NCP and both Xtensa checks
passed with existing radium warnings on Xtensa. Local artifacts under
`build/deps-dec26/upgrade/` include `full-audit.json`, `prod-audit.json`,
`rust.json`, `review.cjs`, `*-final.log`, `esp-lib.log`, `ncp.log`,
`ziggurat-ot.log` and `esp-public.log`.

## December 26 pilot deployment

**Physical pilot, 2026-12-26 UTC.** Same checkout as the
[dependency upgrade](#december-26-dependency-upgrade), Debian 13 amd64
guest, Node 24.24.0. From the repository root with the x86-64 musl sysroot
and cached dependencies, built the sole existing standalone owner with

```sh
cargo-zigbuild build --manifest-path coordinator/Cargo.toml --offline --locked --release --target x86_64-unknown-linux-musl --bin fabric-coordinator
```

The executable SHA-256 was
`6d85e19a040c0cd9ddded0dec591a13f4e8614874fa7fb312a8679eada33fc64`.
The candidate read the existing counter and registry data before the stop.
The client and observer stopped first, followed by the coordinator with
exit status zero. Stop at 21:10:43, ready at 21:10:52. The configuration,
handover records and AP inventory digests matched. Both counter limits
advanced by 4,096. No AP firmware, broker or PAN changes.

[General ZCL](../../integrations/zigbee2mqtt/README.md#general-zcl-commands)
was enabled on the host and client. MQTT `bridge/info` reported Zigbee2MQTT
2.14.4, Herdsman 11.3.0 and converters 26.139.0 on channel 25 with joining
closed. Both APs verified live. All six interview records remained present.
From 21:11:22 to 21:11:25 the client sent sequential MQTT `/get` requests
with an empty string for each property. Each returned a fresh state and
the observer recorded six cluster 6 read responses.

| Device | Property | MQTT elapsed (ms) |
| --- | --- | ---: |
| JR-ZPM03 | state | 143 |
| TS011F plug | state | 188 |
| Two-channel switch | state_left | 1227 |
| Two-channel switch | state_right | 714 |
| TS0011 | state | 253 |
| ZB-DL01 | state | 170 |

The observer negotiated [ingress](ingress.md#what-the-event-proves).
During this window the SLZB forwarded five secured read responses and
SMHUB Slot 2 forwarded one. Only the first device match used IEEE, the
other five used short addresses. The six ingress observations and six
delivered frames have no shared packet ID. This short run verifies reads
on five devices. It did not exercise the sleeping sensor, actuation,
new joins, HA discovery or outage recovery. Site logs are private.

## December 26 MQTT cutover

**Physical pilot, 2026-12-26 UTC.** Same build and guest as above.
With the previous publisher offline, the Zigbee2MQTT service alone
restarted at 21:22:45 against the existing Home Assistant broker.
The client kept the original MQTT base topic and mapped names by IEEE
address. All six previously paired devices appeared with the intended
names. Joining remained closed. The coordinator and observer kept
their processes.

Between 21:23:27 and 21:23:32 three non-retained MQTT `/get` requests
returned fresh switch states in 211, 1214 and 705 ms. The observer
recorded three cluster 6 read responses. No actuation was requested.
[Discovery publication](../../integrations/zigbee2mqtt/README.md#replacing-an-existing-zigbee2mqtt-instance)
remained off pending the remaining interviews. The broker retained
discovery entries for five of the six paired devices. The existing
two-channel switch initially appeared unavailable in Home Assistant.

All 33 prior device discovery records required both bridge and device
availability. At 21:28 UTC both switch channels responded to `/get`.
The bridge was online but the retained device status was offline.
Zigbee2MQTT 2.14.4 defaults to disabled availability checks. Enabling
`availability.enabled` and restarting the client alone restored retained
online status for all six paired devices. Fresh reads took 910 and 712 ms.
Operation in HA was confirmed by the operator. The remaining entity mappings,
area assignments and automation behavior have not been verified.

## Partial migration during MQTT cutover

**Physical observation, December 26, 22:01–22:03 UTC.**
Same pilot builds as the [MQTT cutover](#december-26-mqtt-cutover).
At 22:01:28 the local interview database and retained `bridge/devices`
matched on 23 non-coordinator addresses. All had successful interviews
and retained online status. The [observer](ingress.md) completed its
sweep at 22:01:23 with two unavailable router tables. Both APs listed
all 13 routers. The former `pilotLqi` function
returned null for multiple qualifying reporters. The ten end devices
each had one child entry in this sweep. The lowest child LQI was 47.

Three devices lacked an active route in the snapshot. Sequential
non-retained OnOff `/get` requests to the two affected routers timed
out with `delivery=pending observed=none`. The two-channel switch
returned a fresh left-channel state in 853 ms. Neither the route
snapshot nor retained availability alone establishes reachability.
No actuator commands were sent. One router was reported unpowered,
while power had just been restored to the other. The latter
resumed traffic at 22:03:04 and answered the repeated read in 220 ms.
The unplugged router timed out again. Both stayed paired.

Retained HA discovery covered 20 of the 23 current addresses. Another
13 addresses had 136 retained discovery topics but no current interview.
Device replacement can leave the same command topic associated with
a different IEEE address. Verify the registry before removing entries.

## Directional LQI in WindFront

**Host simulation, December 27.** From the repository root on
Darwin 27.3.0 arm64 with Node 24.13.0 and npm 11.19.0, `sh tools/test-client.sh`
passed 48 adapter, broker and observer tests and seven frontend checks.
The [staging script](../../integrations/zigbee2mqtt/stage.cjs) pins the
HomePage and DeviceCard assets from [WindFront 2.15.5](https://www.npmjs.com/package/zigbee2mqtt-windfront/v/2.15.5)
(accessed December 27). The TLS fixture returned 101 and 0 from the
router and 137 in the reverse direction. The display selected 101.
The two plain assets matched their Brotli versions after decompression.
The [adapter tests](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
cover incomplete and expired tables, inventory changes and address reuse.

**Physical pilot, December 26 UTC.** Same guest as the MQTT cutover.
Replaying a private observer sweep from 22:05 UTC through
[`pilotLinks`](../../integrations/zigbee2mqtt/ziggurat.cjs) found 11 routers
listing at least one AP, one listing only other routers and one missing
table. One device reported 111 and 1 while both APs listed it at 255.
This agrees with the [earlier directional measurements](stability.md#december-25-bidirectional-lqi).
Only Zigbee2MQTT restarted at 22:14:13. Both existing authenticated
status routes and both asset encodings returned HTTP 200. The initial
WebSocket snapshot carried empty measurements for 23 devices.

The scheduled sweep populated the open WebSocket from 22:15:55 UTC.
At 22:16:19 a second connection confirmed 11 routers with AP readings
(including a 0/0 pair), one with a peer at 201 and ten end devices with
one reporting parent each. Only the unplugged router lacked a fresh
table. The broker listed it offline. All 23 names and interviews matched.
Admission stayed closed and the coordinator and observer kept their
process IDs. No manual radio requests or load commands were needed.
These observations verify the [display inputs](../../integrations/zigbee2mqtt/README.md#reading-lqi-in-windfront).
They do not identify the active route or measure packet delivery.

**WindFront activity correction, December 27.** A screenshot
showed a long `fabric_lqi.aps` array overflowing Recent activity. The
WindFront 2.15.5 store (`updateDeviceStates`, `index-CZ6p8p5_.js`) compares
merged snapshots for both activity views. Its original comparison ignored
only `last_seen`. Excluding the overlay keys at that point preserves the
full state for cards. In the same host environment, `sh tools/test-client.sh`
passed 48 + 8 checks. The staged comparison suppressed LQI-only updates
and expiry, retained a simultaneous switch transition, and preserved
ordinary LQI changes for sources without the overlay.

**Pilot deployment, 22:36:27 UTC on December 26.** Replaced only the
WindFront index module and its Brotli copy. Both HTTPS responses matched
the tested assets byte for byte. The client, observer and coordinator
kept their process IDs. A fresh WebSocket snapshot still included
diagnostics for 23 devices with joining closed. The browser must reload
the module to pick up the activity filter.

A follow-up screenshot showed a normal update in Recent activity.
It also showed missing readings for one online router and three children.
At 22:36:03 UTC the observer logged `table_unavailable` after 11 successful
samples for that router. At 22:38:40 a single read-only Mgmt_Lqi retry
returned 17 rows in 788 ms. The WebSocket then supplied both AP values
and all three child readings, with 12 direct and 10 parent readings in
total. A single missing parent table can obscure several measurements.
The cause of that missed sample remains unknown.

## Neighbor table retry

**Host simulation, December 27.** Same Darwin arm64 environment
and locked dependencies as the WindFront checks above. From the root,
`sh tools/test-client.sh` passed 50 adapter, broker and observer tests
and eight frontend checks. [Observer cases](../../integrations/zigbee2mqtt/tests/observe.test.cjs)
cover a dropped later page, other sources during backoff, recovery from
page zero, two timeouts, malformed input, address reuse, AP changes and
shutdown. Adapter and badge cases cover partial updates, stale parents,
zero, fresh replacements and hard expiry. A separate real-time run used
the same loopback fixture, acknowledged the first AP Mgmt_Lqi send
and omitted its response. The adapter timed out in 10,001 ms. The next
request went out 10,005 ms after the failure. Its successful reply
produced one first failure, one retry and one recovery.

**Physical pilot, December 26 UTC.** At 22:47:40 the client restarted,
followed by the observer. The coordinator retained its PID. The first
sweep finished at 22:47:57 with 16 sources (coordinator, two APs and 13
routers). The unpowered router's table read failed after 502 ms without
a timeout. The [retry policy](../../integrations/zigbee2mqtt/README.md#neighbor-table-retries)
therefore logged one first failure and zero retries. The cause of this
early error was not classified. At 22:48:23 the WebSocket supplied
12 direct readings and ten unique parent readings. Both badge assets
matched their staged plain and Brotli versions over HTTPS. The broker
and interview database agreed on 23 devices. Joining was closed. No
timeout was induced on the physical network.

**First observed radio retry, December 26 UTC.** The 22:52:46 sweep
recorded two first timeouts in 16 sources, two retries and one recovery.
At 22:53:03.135 a powered router timed out. Its retry took 673 ms and
completed at 22:53:14.983, implying about 11.175 seconds between attempts
after the timeout. Another table read was in flight at the ten-second
mark. The WebSocket showed fresh child values 94 and 78 from this router
even with both direct AP readings at zero. The unplugged router failed
again. The pass ended at 22:53:32.303. This confirms recovery and failure
accounting on the pilot. The direct LQI values alone cannot identify
the forwarding path or the reason for the timeout.

## December 27 overnight checkpoint

**Physical pilot, UTC.** The 12-hour window from 2026-12-26 20:09:12
to 2026-12-27 08:09:12 spans commissioning and client deployments.
The first observer coverage record with 23 devices was at 22:01:23.
Use only the 113 consecutive sweeps from the [retry deployment](#neighbor-table-retry)
at 22:47:46 for comparable statistics (9 h 21 min). Same Debian amd64
host and Node 24.24 client. No control commands or forced failures
during collection. At the end, retained MQTT names and interview
identities agreed for 23 devices. Only the intentionally unpowered
router showed offline. HA discovery publication remained disabled.

| Observation | Result |
| --- | --- |
| Twelve powered routers, first Mgmt_Lqi attempt | 1,336 of 1,356 (98.53%) |
| Same reads after retries | 1,354 of 1,356 (99.85%). 18 of 19 retries recovered. One error was ineligible. |
| Unpowered router | 113 first failures, 91 retries, zero recoveries |
| End devices | 1,130 of 1,130 expected child rows. Each of the ten appeared under the same single parent across samples. |
| AP ingress | Both APs in all 113 intervals. 29,734 and 13,017 ingress records before deduplication. |
| Application traffic | 10,614 observed ZCL frames, including 5,820 reports. No leaves, three join/rejoin events for one device in the first 12 minutes. |
| Coordinator route reads | 83 of 113 usable. All 30 unavailable results followed a pass that included a retry. Time from neighbor stats to first snapshot was 0–5 ms across passes. Cause unresolved. |

The unpowered router kept every overall snapshot incomplete. Compare raw
child rows directly. Suppressed change events do not establish stable
routes. A rejoin coincided with one skipped AP table. Mgmt_Lqi success
measures table collection only. Ingress counts may include copies.

The coordinator and observer retained their processes. The client exited
at 22:53:27 and 22:54:24 UTC with an undefined payload at
`zigbee-herdsman` 11.3.0 `Device.#waitForOtaCommand` (mapped
`device.ts:1529`, accessed December 27). The service restarted at
22:53:42 and 22:54:39, then remained running. Reproduce OTA cancellation
on loopback before attributing the fault. The journal also contained
605 timed out `genTime.readRsp` sends, including 334 and 263 to two
radiator thermostats. Three configuration attempts for the first
thermostat timed out. These errors do not prove the devices failed to
set their clocks or that heating control failed.

The private capture contains 92,715 records across two observer journal
segments. SHA-256 `bfa39430097c33509f9814af193ed7f8db92573fa1cc9bf4810990785bb2b081`.
For the same run, select the half-open UTC window from oldest to newest,
group events by heartbeat, count each table once by source and attempt,
and match final failures with the contemporaneous inventory. Compare
against the client service journal for the shorter window. Exact site
commands, raw records and per-device results stay in the private lab log.

## December 27 client and observer fixes

**Loopback, 2026-12-27.** From the repository root on macOS arm64
(Darwin 27.3, Node 24.13, npm 11.19), `sh tools/test-client.sh` passed
54 adapter, MQTT and observer tests plus eight frontend tests. The
[adapter regressions](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
failed against the previous adapter. In
[Herdsman 11.3.0](https://unpkg.com/zigbee-herdsman@11.3.0/dist/controller/model/device.js)
`Device.#notifyOta` registers a waiter before sending. A simulated send
failure made cancellation deliver an empty payload to
`#waitForOtaCommand`, reproducing the overnight `clusterID` exception.
Cancellation now removes the waiter and timers without delivering a
frame. This reproduces a crash path. The initiating send failure on the
physical network remains unknown. No OTA session was started there.

The [pinned driver](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/aps.rs)
`aps_ack_timeout` allows 5,000 + 7,680 ms after handoff for a sleepy
destination behind another parent (sources accessed 2026-12-27).
The client's 10 s timer could expire first. The adapter now allows at
least 15 s for a standard HA Time read response without a ZCL waiter.
The delayed-confirmation test covers success and an explicit APS ACK
timeout. No automatic resend or change to ordinary command budgets.

**Physical pilot, UTC.** Same Debian 13 amd64 host, Node 24.24,
Zigbee2MQTT 2.14.4 and two APs as the overnight run. Restarted the
client at 08:25:09 and observer at 08:28:36. The coordinator process
stayed up. At 08:34:28 all three services were active without an
automatic restart. Admission stayed closed. At 08:34:32 the broker and
interview database agreed on all 23 names and identities. One
deliberately unpowered router was offline.

- The [local handler](../../coordinator/src/client/local.rs) reads the
  current routing table for each page. At 08:29:27 and 08:34:13 the
  advertised total changed mid-read. Each time the observer discarded
  the pages and recovered 22 entries in 1 ms after a 100 ms delay.
  This explains two live failures. Earlier journals lack the reason
  for the 30 overnight failures. Both surveys received 15/16 neighbor
  tables, including 12/12 powered routers. Each identified one parent
  for each of ten children. The [observer](../../integrations/zigbee2mqtt/README.md#managed-ap-inventory)
  retains the incomplete flag and positive observations separately.
- Six consecutive Time replies to one Aqara E1 ended with APS status 7
  at 08:25:57–08:30:56. Its next Time request at 08:31:43 had no logged
  send error. The other E1 still had two configuration timeouts. Both
  returned ZCL `UNSUPPORTED_CLUSTER` (0xC3) to a direct read of Time
  attributes 0, 1, 2 and 7. Overnight gaps of nearly an hour occurred
  between bursts. Silence does not verify clock synchronization.
- Seven read-only battery voltage probes to the first E1 succeeded
  3/3 with stack routing and 3/3 with an explicit intermediate router.
  The single explicit AP-to-parent path timed out. These small samples
  cannot distinguish path loss, buffering and missed return ACKs.
  Routing policy remains unchanged. Compare response failures with
  parent polling and delivery traces during a future burst.

The lab record holds the private commands, deployed hashes, rollback
paths and the second inventory snapshot. No thermostat settings,
firmware or broker configuration changed.

## December 27 WindFront map

**Loopback and browser.** On the same macOS arm64 setup,
`sh tools/test-client.sh` passed 54 adapter, MQTT and observer checks
and nine frontend checks. The [TLS test](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
scans two APs with an active next hop absent from the coordinator's
neighbor table, ignores an inactive route and removes a withdrawn AP.
One router rejects Mgmt_Rtg with 0x84. The final test verifies one
request to that router. Both the plain and Brotli map assets passed
the syntax and equivalence checks. A local Chromium replay exercised
view switching, a specific destination, minimum LQI and offline links.

Source inspected December 27 in the [locked packages](../../integrations/zigbee2mqtt/package-lock.json).
Zigbee2MQTT 2.14.4 [NetworkMap.networkScan](https://unpkg.com/zigbee2mqtt@2.14.4/dist/extension/networkMap.js)
associates routes with reported neighbors. WindFront 2.15.5
[RawNetworkMap](https://unpkg.com/zigbee2mqtt-windfront@2.15.5/dist/assets/RawNetworkMap-CxakDboU.js)
selects a subset of sibling links and sizes nodes by centrality.
The [staged map](../../integrations/zigbee2mqtt/README.md#windfront-network-map)
uses independent active next-hop records for its route layer.

**Physical pilot, UTC.** 34 interviewed devices, two APs and one Linux
coordinator. The initial raw scan with routes ran 10:58:42–11:02:38.
The initiating diagnostic listener timed out at 119 seconds. A second
listener captured the completed scan without another request. The map
had 37 nodes, 332 raw neighbor rows and 53 active routing entries
across 15 distinct directed next hops. Both APs, the coordinator and
one other router supplied route tables. Seventeen routers lacked a
route table, including the deliberately unpowered one. A missing table
leaves a gap. No packet-level path attribution follows from these results.

The final build separates explicit ZDO NOT_SUPPORTED from unanswered
requests. A bounded read-only repeat through the installed extension
with the coordinator, both APs and two selected routers confirmed one
Mgmt_Rtg request per unsupported router at 11:04:03. The complete scan
timing above predates this change. The coordinator and observer stayed
up across both client updates. The raw response (SHA-256
`5e52a0fddddd1c922545167c4571bb5b82c4ce36d1d477c00e3c52b5f5cba73e`),
screenshots, deployment hashes and commands remain in the private lab log.

### WindFront AP link order

**Local replay, December 27, 2026.** Used the physical snapshot above
with all relationship filters enabled, minimum LQI zero and offline
links hidden. Swapped only the order of the two AP table blocks.
[WindFront 2.15.5](https://unpkg.com/zigbee2mqtt-windfront@2.15.5/dist/assets/RawNetworkMap-CxakDboU.js)
(`NeighborIsASibling` selection, inspected December 27) kept one
candidate per source. Tied AP-side entries could win by insertion
order. [Synthetic backbone LQI](stability.md#december-25-bidirectional-lqi)
could also displace measurements at the receiving router.

| Rendered AP links excluding Ethernet | AP A | AP B |
| --- | ---: | ---: |
| Previous, recorded order | 18 | 4 |
| Previous, reversed AP tables | 7 | 14 |
| Corrected, either order | 9 | 15 |
| Corrected, strictly positive router observations | 6 | 14 |

The staged [map](../../integrations/zigbee2mqtt/fabric-map.cjs)
retains every router's measurement of each AP independently. Direct
end-device children still use the AP table. Ordinary router pairs and
active routing tables keep their existing selection rules. Counts
describe observations in this scan and cannot establish traffic load.

On the same arm64 Mac, `sh tools/test-client.sh` passed 54 adapter,
MQTT and observer tests and ten frontend tests. The new regression
runs the pinned renderer over both AP orders. It failed before the
patch. Chromium replay used the saved scan with its age reset in memory
to check both states of the offline filter and the route view. The
pilot received only the plain and Brotli map assets at 15:16:28 UTC
on December 27. Both HTTPS responses returned 200 with the staged
SHA-256 digests. The client, observer and coordinator retained their
processes. Chromium replay with the retrieved, decompressed module
passed. Running the order check on those same bytes reproduced 9 and
15 AP links in both orders. This used the earlier snapshot without
requesting another radio scan.

### WindFront map updates

**Local replay and pilot HTTPS, December 27, 2026.** The managed build
kept WindFront 2.15.5's original filename after modifying its contents.
A fresh table scan can therefore run in a tab with older code. The
screenshots alone do not distinguish a loaded module from an HTTP
cache hit. [Staging](../../integrations/zigbee2mqtt/stage.cjs) now
places an import map before the entry module in the no-store HTML.
The map URL carries the first 16 hex digits of the staged JS SHA-256.

On macOS arm64, `sh tools/test-client.sh` from the repository root passed
54 client and observer tests and 11 frontend tests. The
[regression](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
checks the dynamic import path, import map ordering, digest and Brotli
copies. At 16:39:29 UTC the pilot received the HTML and map module
in plain and Brotli form. All four HTTPS responses matched the staged
files on the Linux guest and Mac. The same three processes stayed up.

Playwright Core 1.65.1 replayed the saved scan locally using the retrieved
HTML and JS. The harness replaced application startup with the pinned
NetworkPage lazy component and served the preceding module at the
unversioned URL. Chromium and WebKit both requested that preload, then
loaded `?fabric=622774e44fd28b76` and displayed **AP → Router LQI**.
Chromium drew grey stale links with the filter off. Headless WebKit
showed the controls but its WebGL canvas was blank, including with a
retained drawing buffer.

**Safari, December 27, 2026.** Four operator screenshots of the same
scan show the new legend and a populated circular graph. With the
filter enabled the offline node remained visible without links.
Disabling the filter revealed grey links marked `stale`. Both Ethernet
links were visible with the APs separated. The Neighbors view reported
one missing LQI table without identifying its owner. The screenshots
confirm rendering in Safari and leave the headless WebKit discrepancy
unexplained.

A later Safari screenshot shows **Active routes** for all destinations
with stale and offline links hidden. Both APs have outgoing arrows.
The view shows 15 directed next hops, 11 explicit NOT_SUPPORTED replies
and six missing routing tables. The earlier count of one missing LQI
table came from a different scan and request. The screenshot does not
identify the six failures or measure traffic per AP. Commands, hashes
and screenshot references are in the private pilot log.

### Pilot network overview

**Private pilot, December 27, 2026.** The existing report timer reads
the observer journal and retained MQTT inventory and availability.
Compare the reported device set with the client database before showing
current counts. Preserve the previous list with unknown availability on
disagreement. The initial page refreshed the summary every 30 seconds without
requesting a radio scan. Packet shares include retries and control traffic.
The observer can report a child's LQI at its parent and a router's LQI
at another router. AP-side synthetic readings are excluded.

At 20:04 UTC the inventory contained 34 devices, 33 online. Both APs
reported traffic. The single offline device also accounted for the
missing neighbor table. The existing HTTPS routes returned 401 without
credentials and 200 with authentication. Coordinator, client and
observer process IDs remained unchanged. Local Chromium and WebKit
replays exercised mobile and desktop layouts, stale reports, missing
AP observations, inventory changes, filtering and expanded details.
These tests did not interrupt a physical AP. The private log records
commands, file digests and screenshots. Independent service health
and the [proposed API](../adr/0012-fabric-panel.md#proposed-local-api)
still need verification.

### Bilingual overview and live events

**Host replay, December 27, 2026.** Chromium and WebKit loaded the
private pilot page over loopback HTTP with a recorded inventory and
simulated events. Both browsers selected Ukrainian and English from
the browser locale and remembered an explicit choice after reload.
Switching languages preserved a device search and expanded details.
Both layouts fit tested widths from 320 to 1,024 CSS pixels. The replay
also checked delayed journal writes, a second viewer, a new inventory,
journal rotation, disconnection, reconnection and a browser without
EventSource. A stale summary still produced unknown network status.
The replay does not measure radio latency or physical fault detection.

**Live summaries, local WebKit page.** With streaming disabled, the
browser received two pilot reports generated 32 seconds apart. It kept
the search and open details across the refresh. Both AP packet counts
advanced. The reports listed 33 of 34 devices online.

**Private pilot, December 27, 2026, 21:04 UTC.** The bilingual page
and its Server-Sent Events endpoint share the existing HTTPS service.
All three routes returned 401 without authentication and 200 with it.
Only Zigbee2MQTT restarted. The coordinator, observer and MQTT broker
kept their process IDs. The retained inventory matched before and after
the update.

A client on the same guest received two summary notifications 32 seconds
apart and ten new ingress records across both APs. From journal timestamp
to event receipt, the median was 505 ms and the range was 6–718 ms.
This small sample excludes the initial replay, browser rendering and
time before observation. The journal reader checks for updates every
750 ms while a viewer is connected. Device availability follows client
publications. Inventory and LQI still depend on the report and survey
schedules. A client upgrade can replace this private integration.

## Alpha model compatibility

**Host replay, December 27, 2026.** Zigbee2MQTT 2.14.4, Herdsman
11.3.0 and converters 26.139.0 resolved 34 completed interview records
to the same 18 model labels as the starting inventory. A private replay
used the saved manufacturer, model, application version and endpoint
descriptors with synthetic addresses. The [shared tests](../../integrations/zigbee2mqtt/tests/models.test.cjs)
use synthetic examples, one per model. All 34 private examples and all
18 shared examples passed the selected cases below.

| Model | Checked behavior |
| --- | --- |
| JR-ZPM03, JR-ZPM01, T440, TS011F_plug_1_1 | Select the plug variant, send On and Off, request state and convert OnOff reports |
| TS0001_power, TS0011 | Single relay command, read and report |
| TS0012, QBKG39LM | Independent left and right state commands, reads and reports |
| TS0013 | Left, center and right state commands, reads and reports |
| TS0115 | Five state channels on endpoints 1, 2, 3, 4 and **7** |
| YSR-MINI-01_dimmer | OnOff, readback request, brightness command and level report |
| SRTS-A01 | Encode a 21 °C occupied heating setpoint and decode a thermostat report |
| BRT-100-TRV | Encode and decode setpoint via Tuya datapoint 2, observe the asynchronous clock response |
| TH02Z, WSDCGQ11LM | Temperature and relative humidity reports |
| IH-K663 | Tuya double press |
| TS0601_soil_3, ZG-303Z | Soil moisture via Tuya datapoints 3 and 107 respectively |

The TS011F variant with manufacturer `_TZ3000_okaz9tjs` and application
version 100 resolves to JR-ZPM03. Omitting its version selected LSPA9.
Retain fingerprint details when reproducing converter behavior.

Outgoing calls use the pinned converters, Herdsman endpoints, the Fabric
adapter and a loopback WebSocket peer. The peer supplies simulated replies.
Incoming cases exercise converter functions with decoded message objects.
These checks cannot establish RF delivery, sensor accuracy, battery wake
timing or reporting configuration. The [baseline failures](stability.md#alpha-observation-baseline)
remain open, as does verification of energy metering and other untested
features. Preserve the [dimmer readback workaround](dimmer.md#missing-onoff-readback).

Reproduce the shared cases on Darwin 27.3 arm64 with Node 24.13.0 and
the lockfile at base `2429345` plus working changes. Run
`npm_config_offline=true sh tools/test-client.sh` from the root with a
populated npm cache. The client suite reported 73 passes including
parent tests, followed by 11 frontend passes.

## Aqara E1 Time replies

**Physical observation, December 27–28, 2026.** This is a partial view
of [day one](stability.md#alpha-observation-baseline). Do not add it to
daily totals. On the same Debian 13 amd64 pilot, the client journal
contained 786 `genTime.readRsp` failures with command 18 status 7.
Three SRTS-A01 thermostats (`lumi.airrtc.agl001`, build `0.0.0_1030`)
accounted for 781 replies with `timeZone` and `time`. Five other devices
each had one failure for `localTime`. No set or configuration error was
logged in this interval.

Count incoming observer `frame` events for cluster 10, kind `other`.
That category includes reads and other commands. Match each failure to
the unique event from that device less than 16 s earlier. One failure
belongs to a frame before the window. For the other 780, the response
UTC field was within 0.501 s of the frame timestamp, consistent with
rounding. Median time to the logged error was 12.775 s, p95 12.854 s.
This agrees with the [stack deadline](#december-27-client-and-observer-fixes).

| E1 | Time events | Matched APS timeouts | Parent in all 176 surveys |
| --- | ---: | ---: | --- |
| A | 256 | 245 | Router 1 |
| B | 207 | 195 | Router 1 |
| C | 349 | 340 | Router 2 |

- Following a matched timeout, the next Time event from that E1 came
  after 58.972–60.440 s in 776 cases and about 119 s in four. For 739 of 749
  consecutive in-window pairs with failures about a minute apart,
  the ZCL transaction number advanced by one modulo 256. This suggests
  fresh queries from the thermostat.
- Of 32 events without a matching failure, 30 had another event after
  3,582–3,643 s. The capture ended before the next event for two.
  All 32 had additional `nwk` ingress from the same device within 15 s,
  compared with two of 780 with a timeout. The [ingress classifier](../../coordinator/src/store/observation.rs)
  groups APS ACKs, control messages and undecoded traffic together.
  These observations cannot confirm an ACK or a clock update.

**Host replay.** In Herdsman 11.3.0, [Device.onZclData](https://unpkg.com/zigbee-herdsman@11.3.0/dist/controller/model/device.js)
answers an incoming Time read using [getTimeClusterAttributes](https://unpkg.com/zigbee-herdsman@11.3.0/dist/utils/timeService.js).
The [general ZCL test](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
injected a synthetic read for attributes 2 and 0 through Zigbee2MQTT
2.14.4. The loopback peer saw one 19-byte reply with the original
transaction number, signed UTC offset, Zigbee UTC time and APS ACK
requested. The [journal parser](../../integrations/zigbee2mqtt/observer/latency.py)
recovered all 786 failures from the same window. The scheduled pilot
still uses its original parser, which omits Time errors.

**Interpretation.** Status 7 means the stack lacked a matching APS ACK
at its deadline. The sample cannot separate a missed device poll, parent
queue expiry, firmware behavior, downlink loss or ACK handling. Ingress
at an AP does not identify the downlink. A [community report](https://github.com/Koenkk/zigbee2mqtt/issues/32307)
describes the same attribute pair on a Sonoff ZBDongle-E during re-pairing.
Its `MAC_NO_ACK` is a different failure at a different layer. Sources
accessed December 28. Compare the same E1 build and parent on isolated
Fabric and stock setups. Correlate the query, parent buffering, polls,
over-the-air reply and ACK with the stack verdict. Heating control and
clock accuracy need independent checks.

**Reproduce.** Use the half-open UTC interval from December 27
21:09:04.573860 to December 28 11:46:57.585859. Read the preceding
minute and following three minutes of observer events to resolve
boundary matches and the next interval. The private extract has SHA-256
`2afc48bcb6adfb97e1e555e21cb3d1823596708f3505aee08e9cf04b13e610f2`.
On Darwin 27.3 arm64 at `cdd4a21` plus working changes, Node 24.13.0,
npm 11.19 and Python 3.15.2, the following passed 73 client, 11 frontend
and three parser checks. Run from the root with a populated cache.

```sh
npm_config_offline=true sh tools/test-client.sh
(cd integrations/zigbee2mqtt/observer && python3 -B -m unittest discover)
```

### E1 firmware and clock behavior

**Published sources, checked December 28, 2026.** The [Zigbee2MQTT
OTA index](https://github.com/Koenkk/zigbee-OTA/blob/720cfa056d82d4d8c2e819c79b8c28338c6f7354/index.json#L2526-L2536)
lists build `0.0.0_1030` for `lumi.airrtc.agl001` (manufacturer 4447,
image type 5017, file version 2590). All three interviews show that
build string. The [regional archive](https://github.com/absent42/Aqara-Firmware-Archive/blob/5b20215448a7a27270c17bd9a70cf249ebc0f172/REGIONS.md)
also lists 1030 for Europe. These are public catalogs. Private or staged
releases may differ.

- [0825 and 0925](https://github.com/Koenkk/zigbee-OTA/pull/195) appear
  in a 2022 update report. The 0925 notes cover button behavior and
  abnormal temperature notifications. [0930](https://github.com/Koenkk/zigbee2mqtt/issues/16345#issuecomment-1454835056)
  appears in a subsequent OTA trace. E1 can report an abbreviated
  version. [Herdsman 11.3.0](https://unpkg.com/zigbee-herdsman@11.3.0/dist/controller/model/device.js)
  substitutes `meta.lumiFileVersion` when available during OTA checks.
- [1030, March 7, 2023](https://github.com/Koenkk/zigbee-OTA/pull/275)
  added schedules and an app temperature graph, changed the valve test
  notification default and mentioned unspecified fixes. Neither those
  [archived notes](https://github.com/absent42/Aqara-Firmware-Archive/blob/5b20215448a7a27270c17bd9a70cf249ebc0f172/Smart%20Radiator%20Thermostat%20E1/lumi.airrtc.agl001/0.0.0_1030/release.json)
  nor [Aqara's schedule description](https://www.aqara.com/uk/product/radiator-thermostat-e1/)
  document a Time retry interval. [ZCL revision 6, §3.12.3](https://csa-iot.org/wp-content/uploads/2019/12/07-5123-06-zigbee-cluster-library-specification.pdf)
  specifies no such client interval.

**Independent observations.** An [EmberZNet 7.4.4 log](https://github.com/Koenkk/zigbee2mqtt/issues/29210)
shows build 1030 reading `timeZone` and `time` at 19:04:39 even though
endpoint 1 lists Time only as an input cluster. Two complete endpoint
descriptors in our sample show the same discrepancy. The third descriptor
is incomplete. [ZHA users](https://github.com/zigpy/zigpy/issues/1640#issuecomment-3193704017)
also saw client traffic on a declared Time server. A [direct clock write](https://github.com/zigpy/zigpy/issues/1366)
returned `UNSUPPORTED_CLUSTER` while a user investigated schedule drift.
That transaction runs in the opposite direction. None of these reports
establish the rate or cause of missed APS ACKs.

**Timer inference from the same private sample.** Between successive
Time events without matching errors, 23 of 29 complete intervals included
at least one timeout. The median count was nine, maximum 102. For each
E1 independently, estimate the short period as the median gap in the
54–65 s band following a timeout (59.696, 59.674 and 59.691 s).
For events without a matching error, measure from the first additional
`nwk` ingress 1 ms to 15 s later to the next Time event. Of 30 observable
gaps, 29 were within one second of 60 short periods. The remaining gap
was within one second of 61. This exploratory fit suggests a device
timer that restarts after an exchange. The ingress type alone cannot
identify an ACK. Check this prediction on a separate window.

The [E1 converter](https://unpkg.com/zigbee-herdsman-converters@26.139.0/dist/devices/lumi.js)
uses [quirkCheckinInterval](https://unpkg.com/zigbee-herdsman-converters@26.139.0/dist/lib/modernExtend.js)
to set a one-hour client queue lifetime. [Read Attributes Response](https://unpkg.com/zigbee-herdsman@11.3.0/dist/controller/helpers/request.js)
uses immediate sending. Neither sets the device's Time timer. Keep
counting the timeouts independently of set failures. No evidence here
justifies suppressing the errors or changing firmware.

### E1 timer cross-check

**Retrospective physical sample, reviewed December 28, 2026.** The
same pilot retained 12 hours of earlier traffic, December 27 from 09:00
inclusive to 21:00 UTC exclusive. This overlaps the pre-trial baseline
and excludes the initial E1 sample. All 144 observer heartbeats were
present, maximum gap 300.003 s. The client restarted twice during
[map updates](#december-27-windfront-map). Thermostat C rejoined.

Applied the [original rule](#e1-firmware-and-clock-behavior) with the
original per-device periods held fixed. Of 708 Time events, 684 matched
APS timeouts. The next event came after 54–65 s in 679 cases, about
119 s in four and 1,635 s in one spanning a leave and rejoin. The
three set failures and four configuration failures counted across the
network are separate from these Time failures.

| E1 | Time events | Matched timeouts | Within one second of 60 periods | Largest absolute error |
| --- | ---: | ---: | ---: | ---: |
| A | 326 | 319 | 6/6 | 0.343 s |
| B | 236 | 227 | 7/7 | 0.383 s |
| C | 146 | 138 | 8/8 | 0.419 s |

Of 24 events without a logged failure, two lacked a following event
in the capture. One had no additional `nwk` ingress in the prescribed
interval. That event at 11:03:03 UTC coincided with a client restart
and the next Time event followed 59.699 s later. The remaining 21
met the timing prediction. This supports the repeatable timing pattern.
It cannot establish delivery, device clock state or the cause of missed
ACKs. This is the same hardware and the same network.

**Repeat on trial day three.** Retain the original periods, one-second
tolerance and frame matching rules. Count only events starting inside
the day. Allow the same boundary buffers. Report missing ingress,
missing follow-up, ambiguous matches, membership changes and service
interruptions. Do not count an additional period as a match. Check
the client journal separately because the installed parser omits
Time replies. The private extract for the retrospective check has
SHA-256 `fdb0bade12d5b2285f6c435dbe9aeadcad0beb9554d9146ec1dcd3c0ef020681`.
The lab record retains the scripts, residuals and exact commands.

## Delivery after a ZCL reply

**Physical pilot, December 28, 2026, UTC.** During the [SLZB trial](stability.md#slzb-interruption-after-the-routing-update)
the dimmer and plug B returned fresh state in 283 and 492 ms respectively.
Their GETs logged client request timeouts just over 10 s after publication.
The journal cannot show which send notification was outstanding or whether
the adapter matched those responses.

At 16:04:45–16:04:57, with both APs connected, a temporary read-only
Herdsman client ran three rounds on the same two plugs and dimmer.
The host ran Debian 13 amd64, Node 24.24.0, Zigbee2MQTT 2.14.4 and
Herdsman 11.3.0. Read OnOff attribute 0 on endpoint 1 sequentially,
with 1.3 s between requests and a 16 s diagnostic timeout. Match the
three send stages by request ID and the unicast response by device,
endpoints, cluster and transaction number. All nine reads succeeded.

| Stage | Elapsed from send |
| --- | ---: |
| Send accepted (`0x30`) | 0–18 ms |
| Next hop accepted (`0x11`) | 22–84 ms |
| APS success (`0x12`) | 67–132 ms |
| ZCL read response | 100–197 ms |

APS success preceded the reply in every case. Six responses entered
via SLZB and three via SMHUB. This did not reproduce either timeout.
These are direct reads, outside the MQTT path. No service was updated.

**Aqara E1.** Applying the [Time matching rule](#aqara-e1-time-replies)
from 15:42:30 to 16:05:00 linked all 36 events on three E1s to command
18 status 7, median 12.787 s. Eight events began before the interruption,
three during it and 25 afterwards. Time replies already use a 15 s
minimum and expect no further ZCL response. Here the stack reached its
APS deadline. Extending the client wait cannot recover a missing ACK.
The cause remains open. These events are part of day one.

**Source review and loopback, December 28.** The [bridge](../../coordinator/src/client/bridge.rs)
passes the extended timeout flag to the [driver](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-driver/src/zigbee_stack/aps.rs#L214).
For a flagged destination outside the coordinator's own sleepy children,
`Confirm::ApsAck` uses `aps_ack_timeout` plus `transaction_persistence_time`
([defaults](https://github.com/zigpy/ziggurat/blob/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates/ziggurat-zigbee/src/constants.rs#L276),
5 s + 7.68 s after handoff, accessed December 28). The [send tracker](../../crates/ziggurat-protocol/src/send_tracker.rs)
reports handoff and APS delivery separately. A 10 s client timeout can
therefore precede the stack verdict.

The [regression](../../integrations/zigbee2mqtt/tests/adapter.test.cjs)
delayed the APS verdict to 120 ms after an immediate reply with a 60 ms
request timeout. The old client timed out. The updated adapter accepts
late success and propagates status 7 without replay. With a simulated
handoff at 2 s and no verdict, the request ID retires at 17 s. Missing
acceptance or handoff still expires at the original deadline. See
[diagnostic fields](../../integrations/zigbee2mqtt/README.md#general-zcl-commands).
The change awaits physical verification.

From the repository root on Darwin 27.3 arm64 with Node 24.13.0,
npm 11.19.0, cached dependencies and Python 3.15.2, these passed
76 client tests, 11 frontend tests and four journal parser tests.

```sh
npm_config_offline=true sh tools/test-client.sh
python3 -B -m unittest discover -s integrations/zigbee2mqtt/observer -p test_latency.py -v
```

The private run record retains the probes, timings, event extract,
checksums and test logs.
