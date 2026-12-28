# Hardware and physical tests

**Experimental as of 2026-12-28.** A Linux guest runs the coordinator,
Trust Center and Zigbee2MQTT. The pilot kept its existing PAN through a
[physical handover](evidence/handover.md#physical-handover). Both APs
answered neighbor queries again after the [reviewed Slot 2 start](evidence/hub-restart.md#first-reviewed-start).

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
| [December 24 power loss](evidence/stability.md#december-24-power-loss) | The guest and SLZB resumed traffic. Five devices sent 1,590 frames. Slot 2 [blocked startup](evidence/hub-restart.md#december-24-blocked-start) after an unclean stop and failed all 288 table queries. The LED controller was already quiet before the outage. |
| [SMHUB 1.0.3.beta1](evidence/hub-restart.md#december-25-smhub-update) | The service, AP binary and saved counters survived the owner's update. The supervisor again refused startup because the prior stop was unclean. |
| [Slot 2 supervisor](evidence/hub-restart.md#first-reviewed-start) | After the owner started the updated service, Slot 2 returned its table in 138 ms and SLZB in 130 ms. All six device snapshots were complete. A [later hub reboot](evidence/stability.md#hub-reboot-and-competing-mqtt-publishers) brought Slot 2 back automatically and exposed a competing MQTT publisher. |
| [December 25 delivery](evidence/stability.md#december-25-bidirectional-lqi) | Five fresh endpoint reads and six alternating plug reads succeeded. Only the SMHUB receive counter advanced during each Zbeacon read and only the SLZB counter during each original plug read. Coverage still overlaps. |
| [Powered SLZB with UDP blocked](evidence/stability.md#slzb-answered-over-zigbee-during-a-longer-interruption) | SMHUB carried a routing table reply from SLZB in 237 ms. Scheduled neighbor queries also reached SLZB. Delivery for children behind the isolated AP remains open. |
| [Paired S3 update](evidence/update.md#paired-s3-update-on-an-enrolled-u) | The enrolled SLZB booted OTA0 and reported the running and bundled MG24 versions. The radio application stayed unchanged. Both APs answered neighbor queries. |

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

Use Zbeacon and the original plug to [check packet ingress](development.md#next-test)
under normal power. Reserve the following trial for a site where RF
isolation can be verified. The alternative with
two identical SLZB units remains untested. No purchase is required for the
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

## Sleepy device return trip

Future isolated lab trial, after the uninterrupted observation window
and separate approval. Keep Ethernet, AP power and firmware unchanged.
Use a previously paired sleepy device and an unaffected reference in
each zone. Keep admission closed throughout. Do not reset or re-pair.

1. Record UTC time, the stable device alias tied to its IEEE, current
   short address, PAN, coordinator, reporting interval and normal wake
   behavior. Establish bidirectional traffic through A and a complete
   child survey. Verify RF isolation independently. An intermediate
   router can be the parent even if A is the Ethernet hop.
2. Move only the test device to B. Log the last confirmed payload on A,
   move time, any join or rejoin and the first fresh report and read
   response after a normal wake on B. Keep recording both references.
   Count missed and duplicate reports against known stimuli. Report the
   observed delivery gap separately from the time since the move.
3. Use [observer events](../integrations/zigbee2mqtt/observer/observe.cjs)
   to compare `join_or_rejoin.via`, `snapshot.children`, `parent` and
   `hop`. Record authenticated ingress when available. Never infer a
   parent from the next hop alone. With two claims or incomplete surveys
   leave the parent unresolved. Record the last dual claim and first
   complete survey without the former claim, or mark expiry unobserved.
4. Repeat B to A. Require both directions of traffic on each leg,
   the same IEEE and PAN, closed admission, no leave, and uninterrupted
   reference traffic. Record any short address change. Stop if the
   identity changes, pairing becomes necessary or a reference fails.
   Return the device to its original location and preserve the logs.

The [earlier relocation](evidence/stability.md#sensor-parent-change)
had other RF paths. The [simulated round trip](evidence/scale.md#readiness-and-return-path)
forces a rejoin and excludes spontaneous discovery time.
