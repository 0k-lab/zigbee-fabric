# Fresh guest staging

2026-12-14, base `47e237d` plus installer and client changes. Darwin 27.2
arm64, Python 3.15.2. The [stager](../../integrations/systemd/stage.sh)
used the prepared amd64 binaries, tested adapter tree and Linux Node
24.24.0. SHA-256 of the executable extracted from the
[Linux x64 archive](https://nodejs.org/dist/v24.24.0/node-v24.24.0-linux-x64.tar.xz)
was `33a44002e9325102d5c6b62ded489d780fa5de598991538bc3c83187718ce48f`.
The observed payload SHA-256 was
`7c2f45dcc786395f48793cd7d4938204ec5edc9afe8c571d2d0816505c0d742d`.
Tar timestamps and build metadata vary between runs.

From the repository root, prepare the
[package](../../integrations/systemd/README.md#prepare-the-package)
with the host checks complete. Use `build/guest-verified` as the output
directory. Run this test on the resulting package.

```sh
docker run --rm --network none --platform linux/amd64 --read-only \
  --tmpfs /tmp:exec,mode=1777,size=512m \
  -v "$PWD/build/guest-verified:/bundle:ro" -v "$PWD/integrations/systemd:/check:ro" \
  python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7 \
  python3 -IB /check/test-install.py /bundle
```

The [offline test](../../integrations/systemd/test-install.py) ran under
amd64 emulation in Debian 13. It loaded the managed adapter with the
packaged Node, generated a synthetic PAN with the specified AP endpoint,
checked the zero key placeholder and both discovery settings, and rejected
a second provisioning attempt. Switching the release symlink preserved
all PAN files and a synthetic client database byte for byte.

The test then emptied the synthetic AP registry, started the packaged
coordinator with an explicit temporary `--fabric` directory and waited
for `READY=1`. The fresh-install guard detected that process. The
[observer](../../integrations/zigbee2mqtt/observer/watch.cjs) connected
over loopback, recorded a heartbeat, coverage and a clean stop. The test
checked the identity-only config, stable aliases and rotation to four
private files with a reduced 140-byte limit. Duplicate provisioning
prints an expected error about a new `--output` directory.
The packaged registry tool verified one issued AP on disk before clearing
the synthetic inventory and zero live APs afterwards. Local logs in
`build/stability-{stage,smoke}.log`.

Debian 13 systemd 257.13 also verified all three templates with the
units and executables mounted in an isolated amd64 guest as in the
[guest checks](guest.md).

```sh
systemd-analyze verify ziggurat@0200000000000001.service \
  ziggurat-z2m@0200000000000001.service ziggurat-observer@0200000000000001.service
```

## Home Assistant boundary

The [frontend fixture](../../integrations/zigbee2mqtt/tests/frontend.test.cjs)
verified retained MQTT discovery for a simulated light, including state
and command topics. In a separate network namespace on Debian 13.8 amd64,
Mosquitto 2.0.21 enforced the generated ACL with synthetic credentials.
The private harness used `unshare -n bash -se`, loopback only, port 28884
and MQTT v5 QoS 1. HA read retained discovery and state and wrote device
set/get and discovery status. Writes to admission, device removal,
state, discovery config and another base topic were denied. Anonymous
connections failed. The pilot broker and HA instance were outside this test.

**Open checks.** Run init, update, systemd reboot, a real HA client and
device traffic together on a fresh isolated guest before wider use.
The [guest startup test](guest.md) covered coordinator notification and
simulated crash recovery separately.
