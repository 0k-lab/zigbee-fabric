# Hardware and physical tests

**Experimental as of 2026-12-14.** The mixed pilot demonstrated a working
Ethernet path through one remote AP. A deployment with two physical APs
and migration of an existing PAN remain unverified.

| Hardware | Role in the pilot |
| --- | --- |
| SMLIGHT SMHUB Essential | Linux coordinator and Trust Center. The MG21 in Slot 2 was held in diagnostics mode for the Ethernet-only test. |
| SMLIGHT SLZB-06Mg24U | Remote Zigbee router running on the ESP32-S3 with an MG24 radio and W5500 Ethernet. |
| TS011F plug and LUMI wall switch | Standard devices used for command, readback and recovery tests. |

## Physical results

With both infrastructure radios active, the RF coverage of both zones
overlapped, allowing fallback. With coordinator RF disabled, the plug joined through the
remote AP and the sleepy switch remained paired.

| Check | Observation |
| --- | --- |
| Ethernet available | 20 of 20 reads per device succeeded. |
| Zigbee traffic blocked on Ethernet | No matching replies in 19 attempts across two interruptions. Both devices recovered after the link returned without re-pairing. |
| Zigbee2MQTT | 25 of 25 MQTT reads across two launches. One initial switch configuration read timed out. Both channels responded after restart. Separate tests verified plug control and four unsolicited button events. |
| First 15 h 13 min | 886 complete device snapshots, one observed parent change and no reported leave. Five-minute samples can miss short outages. |
| [In-place software update](evidence/delivery.md#mixed-hardware-update) | All five devices sent frames after restart. The PAN, coordinator and remote AP retained their identities. No device needed re-pairing. |
| [AP USB update](evidence/update.md#usb-installation) | The owner-key build booted from OTA0 and committed a snapshot. Signed Ethernet installation remains untested. |

## Using the available hardware

One SLZB is sufficient for the first [Linux guest](../integrations/systemd/README.md)
test. The SLZB still pins its first peer in NVS.
Moving the server requires an [endpoint change](evidence/rebind.md) and
[state handover](evidence/handover.md). The old coordinator keeps its
IEEE address on Linux. [Slot 2 as a second AP](evidence/hub-ap.md)
needs a distinct MAC identity and a physical check on the MG21.

An optional [CC2531](https://www.ti.com/product/CC2531) USB dongle can
help diagnose radio traffic with compatible firmware. TI lists it under
ZigBee in [Packet Sniffer](https://www.ti.com/tool/PACKET-SNIFFER)
(checked 2026-12-14). Its 8051 and 8 KB RAM lack a supported Fabric build.
The specific board and installed firmware have not been tested.

## Next hardware test

Use two dedicated SLZB-06Mg24U APs with the same router firmware,
unique credentials and a [Linux coordinator](adr/0009-coordinator-placement.md)
without a local radio. Only one unit is available to this pilot.
Wait for two dedicated units and separate owner approval. No purchases
or changes to the live pilot are authorized.

1. Verify each board revision, memory, UART settings and factory images.
   Establish recovery for both processors and keep backups private.
   [Firmware and board profiles](../firmware/README.md)
2. Verify RF isolation in both directions with Ethernet forwarding off.
   Check both radios locally and exclude other relay paths.
3. Restore Ethernet. Join standard devices through both APs. Check the
   extended PAN ID, channel, coordinator and Trust Center. Verify both
   zones in one Zigbee2MQTT client, including reports and sleepy devices.
4. Interrupt one Ethernet link while keeping its AP powered. Verify the
   coordinator loses contact with that zone and the other keeps working.
   Restore the link and restart each AP and the coordinator independently.
   Check delivery without re-pairing.
5. Record timestamps, firmware hashes, command readbacks, losses and
   duplicates. Remove device identifiers and secrets before sharing.

See [software evidence](evidence/path1.md) and [open risks](development.md#open-risks).
