# ADR 0008 • Collect pilot observations on the hub

Accepted for the sustained test on 2026-12-14.

The owner wants statistics for whichever devices are added later. A
laptop and SSH tunnel are intermittent. Proxmox is available continuously
but would add a host and a connection to the measurement path. The
[physical pilot](../../FEASIBILITY_REPORT.md) verified a working private
Node installation, direct loopback access and initial table discovery on
the hub. Use the hub for this test. Proxmox remains an option for a
separate MQTT broker and application workload under [ADR 0007](0007-managed-zigbee2mqtt.md).

Keep production Slot 1 and the isolated pilot independent. Only the
coordinator owns keys and counters. The observer uses announcements,
joins, leave notifications and neighbor and routing queries. Device
identities stay private, short addresses can be reassigned, and a parent
observation is distinct from a router next hop. Closed admission and
read-only observation are independent. Use bounded admission only when
the owner is ready.

Keep the existing Ethernet-only coordinator profile to test the wired
path. This cannot compare two active infrastructure radios. The recorder
shares a failure domain with the hub and may miss the exact instant
it loses power. Its heartbeat and gap records must accompany device
statistics. Resource and storage
checks remain necessary. This is a test deployment with no boot service.
