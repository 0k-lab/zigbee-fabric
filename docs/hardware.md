# Hardware and physical tests

**Experimental as of 2026-12-15.** A Linux guest now runs the coordinator,
Trust Center and Zigbee2MQTT. The pilot kept its existing PAN through a
[physical handover](evidence/handover.md#physical-handover). Both physical APs
answered neighbor queries on that PAN.

| Hardware | Role in the pilot |
| --- | --- |
| Linux guest | [Standalone coordinator](evidence/lan.md#physical-transfer) and Trust Center on unmodified public Ziggurat. |
| SMLIGHT SMHUB Essential | Second AP. Linux runs the router locally on the hub with its Slot 2 MG21 RCP. |
| SMLIGHT SLZB-06Mg24U | Remote Zigbee router running on the ESP32-S3 with an MG24 radio and W5500 Ethernet. |
| TS011F plug and LUMI wall switch | Standard devices used for command, readback and recovery tests. |

## Physical results

In the [original trial](adr/0006-mixed-zloe.md) the RF coverage of both zones
overlapped, allowing fallback. With the hub coordinator’s radio disabled, the plug joined
through the remote AP and the sleepy switch remained paired. The
[current coordinator](adr/0009-coordinator-placement.md) has no radio.

| Check | Observation |
| --- | --- |
| Ethernet available | 20 of 20 reads per device succeeded. |
| Zigbee traffic blocked on Ethernet | No matching replies in 19 attempts across two interruptions. Both devices recovered after the link returned without re-pairing. |
| Zigbee2MQTT | 25 of 25 MQTT reads across two launches. One initial switch configuration read timed out. Both channels responded after restart. Separate tests verified plug control and four unsolicited button events. |
| First 15 h 13 min | 886 complete device snapshots, one observed parent change and no reported leave. Five-minute samples can miss short outages. |
| [In-place software update](evidence/delivery.md#mixed-hardware-update) | All five devices sent frames after restart. The PAN, coordinator and remote AP retained their identities. No device needed re-pairing. |
| [AP USB update](evidence/update.md#usb-installation) | The owner-key build booted from OTA0 and committed a snapshot. The signed [Ethernet update](evidence/update.md#physical-ethernet-update) booted from OTA1. |
| [Guest cutover](evidence/handover.md#physical-handover) | Five state reads succeeded through the same AP with the hub tunnel stopped. |
| [Second AP](evidence/hub-ap.md#first-device-seen-through-slot-2) | A sixth device joined or rejoined through the hub. The next survey showed an active route via the hub while the plug and dimmer still routed through the SLZB. |
| [Overlapping coverage](evidence/stability.md) | The plugs and dimmer recovered after initial failures when either path was interrupted. With both paths up, 60 parallel state reads succeeded in 20 rounds. |
| [Standalone host](evidence/lan.md#physical-transfer) | All six devices sent frames without re-pairing. Both APs responded and 60/60 parallel reads succeeded. |
| [Public driver on both APs](evidence/esp-port.md#physical-update) | After the [Slot 2 transfer](evidence/linux-ap.md#physical-transfer) and signed Ethernet update, both APs answered the same survey. Two of six devices sent fresh frames in the first four minutes. |

## Using the available hardware

The [second AP](evidence/hub-ap.md#live-ap) uses a distinct working
address. Both APs saw the Zbeacon plug at LQI 255 even as the active
route used the hub. Neighbor visibility alone cannot identify the path.

An optional [CC2531](https://www.ti.com/product/CC2531) USB dongle can
help diagnose radio traffic with compatible firmware. TI lists it under
ZigBee in [Packet Sniffer](https://www.ti.com/tool/PACKET-SNIFFER)
(checked 2026-12-14). Its 8051 and 8 KB RAM lack a supported Fabric build.
The specific board and installed firmware have not been tested.

## Next hardware test

Verify isolated device traffic through Slot 2. The alternative with two
identical SLZB units remains untested. No purchase is required for the
mixed-hardware trial. Keep the production radio excluded.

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
