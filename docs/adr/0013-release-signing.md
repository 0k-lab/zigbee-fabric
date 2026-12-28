# ADR 0013 — Project signatures for SLZB U updates

**Accepted 2026-12-29 for the experimental U release profile.**
[Host evidence](../evidence/update.md#project-signature-rehearsal) ·
[Build and operator procedure](../../firmware/esp32-slzb/README.md#project-signed-u-images)

One project P-256 public key is compiled into a fresh ESP32-S3 application.
The maintainer signs the exact app and full USB image separately, offline.
The same OTA bytes can be installed on all matching APs. Developers can
build with their own release key. Installers must obtain the initial pin and
verification tool independently of an untrusted download.

The signature identifies the publisher. It grants no right to start
maintenance or change an AP's peer or radio. The operator chooses one
specific release for one stopped AP. Each fresh AP generates an independent
32-byte approval secret alongside its bearer token. The private serial
console emits both once. The approval uses HMAC-SHA256 over the installation
domain, the existing single-use challenge and the signed app digest.
The approval secret never travels over HTTP. It is separate from the
project signing key, the bearer, Ethernet transport and Zigbee keys.

The application rejects wrong targets, other signing keys and non-increasing
eight-digit build numbers before erasing the inactive slot. This is a
software update policy. It cannot enforce physical flash security, attest
a boot, protect a compromised signing host or guarantee recovery after a
bad boot. No eFuses are programmed. A deployment still needs a trusted
management segment. HTTP exposes the bearer and allows disruption.

Keep owner-pinned pilots on their existing trust path. Their signatures
cover a device challenge and their stored token format differs. Never
transition by erasing an enrolled AP. This first release profile excludes
rebind and MG24 maintenance. Production key custody, rotation, protected
management transport and migration require separate decisions and tests.
