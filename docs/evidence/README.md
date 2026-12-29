# Verification records

| Question | Record |
| --- | --- |
| What passed on physical hardware? | [Mixed pilot results](../hardware.md#physical-results) |
| What did the 64-peer and two-zone simulations cover? | [Linux coordinator trial](path1.md) |
| Can a Linux guest restart with one AP offline? | [Guest startup and repeated load](guest.md) |
| Can the test PAN move to Linux? | [Single-AP handover](handover.md) · [Second physical AP](hub-ap.md#live-ap) |
| How do I stage a new guest and resume the hub AP? | [Guest package](install.md) · [Guarded restart](hub-restart.md) |
| How did the two APs handle interruptions? | [Failover and timing](stability.md) · [Dimmer and plug setup](dimmer.md) |
| What keeps the hub AP separate? | [Radio](hub-source-match.md) · [Transport](hub-transport.md) · [Counters](hub-counters.md) |
| Which AP forwarded a packet? | [Authenticated ingress](ingress.md) |
| How does a new AP prove possession? | [Setup and replacement simulation](enrollment.md) |
| Can a remote AP change servers or firmware? | [Endpoint change](rebind.md) · [Signed app update](update.md) |
| Can a sleepy device switch APs? | [Secured rejoin simulation](scale.md) |
| What happens during retries or a coordinator restart? | [Delivery and Ethernet faults](delivery.md) · [Interrupted writes](recovery.md) |
| How do I check a transferred backup? | [Archive verification and rollback limits](recovery.md#transferred-backup-verification) |
| Can the Trust Center rotate the network key? | [Counter checks](counter-status.md) · [Key update tests](rotation.md) |
| Can stock Zigbee2MQTT or ZHA attach? | [Client compatibility](clients.md) |
| How many synthetic reports reached the adapter? | [Concurrent load](load.md) |
| Can Fabric run on unmodified Ziggurat? | [Physical transfer](lan.md#physical-transfer) · [Two-zone simulation](upstream.md) · [Final stop](final-sync.md) |
| Can the APs use the public driver? | [Linux router restart](linux-ap.md) · [ESP32-S3 firmware and OTA checks](esp-port.md) |
| Does upstream ot-efr32 remove the MG24 license dependency? | [SLZB and reference board linker maps](ot-efr32.md) |
| Can the shared source build and run without pilot files? | [Repository checks](monorepo.md) |
| What still needs physical verification? | [Acceptance plan](../hardware.md#next-hardware-test) |

For new results include date, revision, platform,
dependencies, exact commands, relevant output, failures and limits.
Separate simulated behavior from physical evidence. Keep identities,
captures, credentials and working state private.
