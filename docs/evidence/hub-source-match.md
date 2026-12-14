# Slot 2 source matching

2026-12-14. The fenced Slot 2 MG21 passed two physical cycles of volatile
table operations while asleep. Only a radio test can check the ACK sent
for a poll.

## What the RCP exposes

Inspected the cached [Simplicity SDK 2025.6.3 tree](https://github.com/SiliconLabs/simplicity_sdk/tree/842ee761bef215971efedffca91a029e6fd164e6)
on 2026-12-14. File hashes matched that tree.

| Property | SDK behavior |
| --- | --- |
| Source match enabled | GET reads the NCP's cached flag. SET calls `otLinkRawSrcMatchEnable`. |
| Short and extended lists | No GET handlers. SET clears a list then adds entries. A failed SET can leave a partial list. Success returns LAST_STATUS(OK). |
| Single entry | INSERT and REMOVE normally echo the item in INSERTED or REMOVED. The SDK can fall back to LAST_STATUS(OK) when a reply does not fit. |

See [dispatcher](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/ncp/ncp_base_dispatcher.cpp),
[handlers](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/ncp/ncp_base_radio.cpp#L254-L376)
and [response generation](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/third_party/openthread/src/ncp/ncp_base.cpp#L1144-L1264).
The [EFR32 software tables](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/protocol/openthread/platform-abstraction/efr32/soft_source_match_table.c)
return OT_ERROR_NO_ADDRESS on a missing entry. `ThreadErrorToSpinelStatus`
maps it to 16394. Extended entries use a 16-bit checksum. Distinct EUIs
can collide.

## Probe and reproduction

For a separately approved, idle bench with disposable volatile tables,
use the same fenced UART guard as the address check with the additional
`--source-match` option. The [probe](../../crates/ziggurat-phy-spinel/src/probe.rs)
does two cycles. In each it reads back the enable flag, installs one
synthetic address of each type, removes each twice to distinguish present
and absent, tests insertion and removal, then checks that clearing removes
the reinserted entries. It accepts 16394 or ITEM_NOT_FOUND for absence.
Success on an absent REMOVE is inconclusive. List mutations are never
retried on timeout. Cleanup attempts both clears and disables matching
before the idle and reset checks. Verify idle independently after any
interruption. No list GET, raw receive, scan or transmit is requested.

Darwin 27.2 arm64, base `0990070` plus these changes. From the root with
Rust 1.100.1, the offline Cargo cache, RISC-V musl target, cargo-zigbuild
0.24.1 and Zig 0.17.1 installed, run

```sh
cargo test --offline --locked -p ziggurat-spinel -p ziggurat-phy-spinel
cargo build --offline --locked -p ziggurat-server --bin rcp-mac-probe
export ZIGGURAT_GIT_VERSION=0990070 SOURCE_DATE_EPOCH="$(git log -1 --format=%ct 0990070)"
cargo-zigbuild build --offline --locked --release --target riscv64gc-unknown-linux-musl -p ziggurat-server --bin rcp-mac-probe
```

34 protocol and 8 PHY tests passed, including incorrect replies, reversed
bytes, partial writes, ignored insertion, inconclusive removal and a
failed clear. The CLI rejected non-UART stdin and a device path option.
RISC-V binary SHA-256
`3da9e2da44fc0bd778953805c2d502336432c3dd498b223b352a950371083d7e`.
Local logs `build/source-match-{protocol,cli,cross}.log`.

On the [same fenced UART](hub-ap.md) at 115200 RTS/CTS, the approved
run with that binary and the site's pinned EUIs returned
`SOURCE_MATCH_PROBE_OK cycles=2 idle=1`. The site wrapper passed the
already-open UART on stdin to
`rcp-mac-probe --factory-eui "$FACTORY" --ap-eui "$AP" --source-match`.
The original binary is retained locally at `build/rcp-mac-probe-3da9e2da`.

## AP radio configuration on the host

After extracting the shared UART guard, the same commands passed 34
protocol and 9 PHY tests. The rebuilt helper SHA-256 is
`f5ff634d5848a085afc3fb5bbdbbdaa8604816dd213b6c0c7b5c97b16dded7c8`.
Local logs `build/ap-radio-{tests,cli,cross}.log`.

The [simulated RCP](../../crates/ziggurat-phy-spinel/src/access_point/tests.rs)
checks the [AP backend](../../crates/ziggurat-phy-spinel/src/access_point.rs)
over HDLC. On each configuration the host verifies the hardware identity,
idle radio and cleared MAC. PHY enable, channel, power, promiscuous mode,
both MAC addresses, PAN and source match enable each require a matching
SET response and separate GET. RX-on-idle and the two lists have SET
responses only. Raw RX is enabled last. Host TX and RX remain blocked
until its GET succeeds. A reset closes the gate. A configuration or table
write failure stops further use. Shutdown requires an idle radio and
stack reset with cleared MAC while preserving the driver's reset stream.
This simulation provides no evidence of over-the-air behavior.

## Independent ACK test still needed

[EFR32 dataRequestCommandCallback](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/protocol/openthread/platform-abstraction/efr32/radio.c#L2676-L2749)
matches the source during reception and requests the Frame Pending bit
from RAIL. This locates the decision on the RCP. Timing and ACK reception
remain unmeasured.

After separate RF approval use an isolated bench channel, throwaway PAN ID
and addresses with no live keys or Ethernet forwarding. An independent
802.15.4 transmitter must issue ACK-requesting Data Requests and capture
the actual ACKs. Keep source matching enabled. For both address formats
compare an empty list, matching entry, nonmatching control and cleared list.
Check sequence number, ACK turnaround and Frame Pending values 0, 1, 0, 0.
Repeat after reset. A missing ACK is a failure, never a zero bit. The RCP's
own ACK metadata alone cannot establish reception by the polling radio.
