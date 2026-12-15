# ADR 0006 — One Linux coordinator and one embedded router for the physical trial

**Accepted for the 2026-12-13 mixed trial.** The [physical results](../hardware.md#physical-results)
cover a Linux SMHUB with Slot 2 MG21 and a separate SLZB router with
ESP32-S3 and MG24. Slot 1 stays outside the pilot. The test covers
mixed hardware and one remote radio. [ADR 0009](0009-coordinator-placement.md)
moved the coordinator to Linux on a separate guest. The hub now runs an AP.

Both sides carry the same inner ZL version 2 frame.
Use one pinned IPv4 endpoint per side and one fresh, independent 256-bit
pair key. Protect every data packet, retry and backbone ACK with AES-256-GCM.
The ZLS2 outer format uses a standard 96-bit nonce, per-sender derived keys
and durable counters. It works with ring on Linux and mbedTLS on the S3.
Neither peer offers a plaintext fallback for this mode. Keep the existing
Linux QUIC mode for its own peers. Porting QUIC to the MCU would introduce
a new TLS/QUIC runtime, memory budget and discovery path for this two-peer test.

Zigbee addressing, routing and commissioning remain in Ziggurat. The local
RCP handles time-critical MAC operations. The router owns local association,
child state and indirect delivery. Reaching the remote child must depend on the
authenticated Ethernet path when infrastructure RF connectivity is absent.

Consequences include explicit provisioning, a stable DHCP assignment, a
private management segment and a separate complete backup of each MCU's
recovery material. A compromised or rolled-back lab state requires a fresh
pair and PAN. The bench provides neither automatic adoption nor production
high availability. See [transport evidence](../evidence/path1.md) and the [hardware gate](../hardware.md#next-hardware-test).
