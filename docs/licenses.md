# Attribution and licenses

Copyright 2026 kricha. Original Zigbee Fabric code and documentation use
[Apache 2.0](../LICENSE). When redistributing, include the license, retain
applicable notices and identify modified files. For derivative works,
preserve the relevant credits from [NOTICE](../NOTICE) as described in
section 4. A copy of NOTICE in the distribution is one way to do this.

## Sources

| Component | Origin and terms |
| --- | --- |
| Imported Rust stack and firmware base | [Ziggurat contributors, revision e961a37](https://github.com/t3hk0d3/ziggurat/tree/e961a37f30ef062154e1f77a2ac66375c1542887), [local adaptations](evidence/upstream.md#source-history), [Apache 2.0](../LICENSE) |
| Coordinator and AP dependencies, adapted test fixture | [Ziggurat driver, stack and simulator, revision 86662bd](https://github.com/zigpy/ziggurat/tree/86662bd97e0c3bee7b78306281dbdbe928edd01b/crates), [Apache 2.0](../LICENSE) |
| [radium 0.7.0](../third_party/radium-0.7.0/) | [MIT](../third_party/radium-0.7.0/LICENSE.txt). This copy disables unsupported 64-bit atomics on Xtensa. |
| [zigbee-herdsman 11.3.0](https://www.npmjs.com/package/zigbee-herdsman/v/11.3.0) | [MIT](../third_party/licenses/zigbee-herdsman.txt) |
| [zigbee-herdsman-converters 26.139.0](https://www.npmjs.com/package/zigbee-herdsman-converters/v/26.139.0) | [MIT](../third_party/licenses/zigbee-herdsman-converters.txt) |
| [Zigbee2MQTT 2.14.4](https://www.npmjs.com/package/zigbee2mqtt/v/2.14.4) | [GPL 3.0](../third_party/licenses/zigbee2mqtt.txt) |
| [zigbee-on-host 0.3.4](https://www.npmjs.com/package/zigbee-on-host/v/0.3.4) | GPL 3.0 or later |
| [zigbee2mqtt-frontend 0.9.21](https://www.npmjs.com/package/zigbee2mqtt-frontend/v/0.9.21) | GPL 3.0 |
| [WindFront 2.15.5](https://www.npmjs.com/package/zigbee2mqtt-windfront/v/2.15.5) | [GPL 3.0 or later](../third_party/licenses/zigbee2mqtt-windfront.txt). The staged build modifies Home and device LQI badges and the activity filter. |

The [2026-12-14 import](evidence/path1.md) modifies the workspace, dependency lock, radio
drivers, protocol, stack, server, simulator and firmware. Changes include
authenticated Ethernet transport, durable state, coordinator startup
without a local radio, AP provisioning and distributed tests.

The [integration script](../integrations/zigbee2mqtt/stage.cjs) patches
pinned npm dependencies in a local build directory. Upstream fragments
and packages retain their own licenses. If you distribute a modified
Zigbee2MQTT or WindFront build, follow the GPL requirements for that distribution,
including corresponding source. Check SDK and dependency terms before
shipping firmware or combined packages.

The [source packager](../tools/package-sources.sh) accompanies the Linux
archives with the project tree and the upstream
[Zigbee2MQTT 2.14.4](https://github.com/Koenkk/zigbee2mqtt/tree/11eb3b11ecf942e1668ffefa250dc039734e30c6)
and [WindFront 2.15.5](https://github.com/Nerivec/zigbee2mqtt-windfront/tree/eedbc739829fa2eb2e9ce2a167081169c3d8f5f0)
sources. Revisions checked on 2026-12-27 against the packaged
`dist/.hash` and npm `gitHead` respectively. The project archive contains
the lockfile, adapter, patch scripts and build instructions. Keep the source
pins in step with dependency changes. Review the full corresponding source
and transitive notices before publication.

## Linux package review

On 2026-12-28 the staged [npm lock](../integrations/zigbee2mqtt/package-lock.json)
had 116 installed non-development package paths. Each had a file named
for a license, notice or copying terms. Four declared GPL 3.0 or later
or GPL 3.0. In addition to the two projects above, the draft now includes

- [zigbee-on-host 0.3.4](https://github.com/Nerivec/zigbee-on-host/tree/1321b316600df2776f5d86055b406576abc0d3be).
  The [npm record](https://registry.npmjs.org/zigbee-on-host/0.3.4) matched
  the lock integrity and supplied the Git revision.
- [zigbee2mqtt-frontend 0.9.21](https://github.com/nurikk/zigbee2mqtt-frontend/tree/4a21fb2780a3a26847ee96a98c49dc3f793c2998).
  The [npm record](https://registry.npmjs.org/zigbee2mqtt-frontend/0.9.21)
  matched the lock integrity but omitted gitHead. The release tag matched
  the packaged changelog, license, index.js and README. The package
  manifest differed in scripts, packageManager and pnpm. Its
  [.gitattributes](https://github.com/nurikk/zigbee2mqtt-frontend/blob/4a21fb2780a3a26847ee96a98c49dc3f793c2998/.gitattributes)
  excludes all files from GitHub archives. The packager exports the pinned
  tree with that filter disabled locally. Confirm the built assets and
  complete build inputs against that tag before publication.

The [Rust notice collector](../tools/rust-notices.py) reads normal dependency
trees for the Linux targets. It includes package source locations and
available root license files in `licenses/rust.txt`. It can include crates
absent from the final executable, such as dependencies of other tools in
the same Cargo package. The tree includes [serialport 4.10.1](https://crates.io/api/v1/crates/serialport/4.10.1/download)
under MPL 2.0. The release review must also cover embedded assets,
prebuilt native code, runtime libraries and notices inside source files.
File presence alone does not establish compliance.

## Radio distribution

Checked the following SDK trees and linker maps on 2026-12-28.
The [firmware workflow](../.github/workflows/firmware.yml) builds the S3
and checks the merged layout. It has no firmware upload step.

- The [S3 application](evidence/esp-port.md#fresh-slzb-u) links ESP-IDF
  [5.5.6](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/LICENSE)
  components including OpenThread, lwIP and Mbed TLS. For binary distribution
  reproduce the notices, terms and disclaimers from
  [OpenThread](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/LICENSE)
  and [lwIP](https://github.com/espressif/esp-lwip/blob/c6f2f878e7b0f86033214b85547d579be43351e3/COPYING).
  [Mbed TLS](https://github.com/espressif/mbedtls/blob/2b96dd8eebe880f304c69976b3c2fa0c5100cbb6/LICENSE)
  offers an Apache 2.0 option. Review the bootloader, remaining IDF components,
  Rust crates and compiler runtimes before distributing the image.
- The [MG24 U build](evidence/install.md#compose-and-the-lab-panel) pulled
  objects from `librail_efr32xg24_gcc_release.a` and `libsl_openthread_cm33_gcc.a`.
  [Simplicity SDK 2025.6.3 License.txt](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/License.txt)
  lists a Zlib exception for the first archive's directory. The second
  lives under `protocol/openthread/libs`, outside that exception. Confirm
  [MSLA](https://www.silabs.com/about-us/legal/master-software-license-agreement)
  terms for this use and any per-file exceptions before redistributing a
  GBL. The Linux bundle contains no Silicon Labs SDK or radio binary.
