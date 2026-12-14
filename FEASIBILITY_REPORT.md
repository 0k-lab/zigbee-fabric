# Zigbee Fabric feasibility

**GO for continued isolated trials. Hold production migration.** As of
2026-12-14, [Path 1](docs/adr/0009-coordinator-placement.md) has a working
Linux coordinator, a software Trust Center and authenticated Ethernet AP
sessions. Two physical APs in RF-isolated zones remain unverified.

## Simulated runtime behavior

The [Linux trial](docs/evidence/path1.md) ran the actual server without
a serial radio and attached Zigbee2MQTT. It grew to 64 simulated UDP
peers, rejected replay and revoked credentials, and resumed after process
termination. Separately, two simulated Zigbee zones demonstrated joins
and cross-zone delivery through one coordinator. The [regression record](docs/evidence/monorepo.md)
includes intermittent timeouts after recovery. Physical capacity and
durability under power loss remain open.

## Physically validated behavior

With the SMHUB coordinator radio held in diagnostics mode, one remote
SLZB-06Mg24U admitted a TS011F plug and retained a sleepy LUMI switch.
Each answered 20 of 20 reads. Blocking only the Ethernet data path
prevented all 19 attempted reads across two interruptions. Both devices
recovered without pairing again. Earlier tests with both radios active
allowed RF fallback between zones.

The pinned [Zigbee2MQTT adapter](integrations/zigbee2mqtt/README.md)
returned 25 of 25 MQTT reads across two launches. Separate trials verified
plug control and four unsolicited button actions. One initial switch
configuration read timed out. Both channels responded after client restart.

The [evidence index](docs/evidence/README.md) covers current findings.
The original device logs and operational records remain private.
See [remaining risks](RISKS.md) and the [hardware gate](HARDWARE_RECOMMENDATION.md).
