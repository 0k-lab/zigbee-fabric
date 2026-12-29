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
  tree with that filter disabled locally. The [tag workflow](https://github.com/nurikk/zigbee2mqtt-frontend/blob/4a21fb2780a3a26847ee96a98c49dc3f793c2998/.github/workflows/release.yml)
  downloads and trims translations before building. On 2026-12-29, 21 of
  the 23 locale files in the tag were placeholders. English matched the
  installed bundle. Basque differed after trimming. The [source step](../tools/frontend-locales.cjs)
  restores all 23 editable JSON files from the pinned npm asset using
  Acorn 8.15.0 without executing the bundle. It verifies the asset hash,
  the English reference, locale list and combined JSON digest. See
  `FABRIC-SOURCE.txt` inside the archive. A byte-identical frontend rebuild
  remains unverified.

The [Rust collector](../tools/rust-notices.py) records source locations
and license texts for the locked normal dependency trees. This includes
some code unused by individual binaries. Both Linux archives supply
[serialport 4.10.1](https://crates.io/api/v1/crates/serialport/4.10.1/download)
as unmodified MPL 2.0 source in `licenses/serialport-4.10.1.crate`
(tar.gz), checked against Cargo.lock. Keep this file with the notices.
Node 24.24.0 ships with its upstream LICENSE. The staged npm tree retains
the installed packages' own notices. The undeclared `glossy` 0.1.7
license is MIT according to its installed LICENSE.

On 2026-12-29 the frontend and WindFront source locks matched the npm
integrities of [Font Awesome Free 6.6.0](https://www.npmjs.com/package/@fortawesome/fontawesome-free/v/6.6.0),
[SVG Core](https://www.npmjs.com/package/@fortawesome/fontawesome-svg-core/v/7.3.1)
and [Free Solid 7.3.1](https://www.npmjs.com/package/@fortawesome/free-solid-svg-icons/v/7.3.1)
and [React FontAwesome 3.5.0](https://www.npmjs.com/package/@fortawesome/react-fontawesome/v/3.5.0).
Keep the [supplied notices](../third_party/licenses/) for code (MIT),
icons (CC BY 4.0) and fonts (OFL 1.1). WindFront's NotoSans-Regular.ttf
credits the [Noto Project Authors](https://github.com/notofonts/latin-greek-cyrillic)
in its name table. Its copyright and OFL text accompany both packages.
Review bundled assets and upstream source correspondence on each release.
This inventory alone cannot establish clearance of every transitive work.

## Radio distribution

### ESP32-S3

On 2026-12-28 and 29 the fresh U app and bootloader link maps were
checked against the [ESP-IDF 5.5.6 license inventory](https://github.com/espressif/esp-idf/blob/880a203ae603d08a94d06aa01e0d6761958e5e9e/docs/en/COPYRIGHT.rst).
The only linked member of `libesp_phy.a` was `phy_override.c.obj`.
The [U packager](../tools/package-slzb-u.py) checks the archive names
in both maps, rejects other PHY objects and includes the IDF Apache
license, component credits, Newlib, FreeRTOS, Xtensa HAL, TLSF,
HTTP parser, [OpenThread](https://github.com/espressif/openthread/blob/43cc05a9bcf780bd758bad53d897e2d88cf8cb75/LICENSE)
and NOTICE, [lwIP](https://github.com/espressif/esp-lwip/blob/c6f2f878e7b0f86033214b85547d579be43351e3/COPYING)
and [Mbed TLS](https://github.com/espressif/mbedtls/blob/2b96dd8eebe880f304c69976b3c2fa0c5100cbb6/LICENSE)
(Apache option). It carries the GCC runtime exception and GPL text for
the Xtensa runtime, the Rust library inventory and local crate credits.
[void 1.0.2](https://crates.io/api/v1/crates/void/1.0.2/download) declares
MIT and names Jonathan Reem but omits the license file. The bundle supplies
the standard MIT text with that attribution. Recheck headers and linked
objects when changing the pinned SDK, compiler, board or Cargo graph.

### MG24

The public U kit carries only the Fabric recipe for the MG24. It uses
the operator's SDK locally. The Linux packages contain no radio firmware.
Do not attach a standalone GBL or a paired S3 image to a public release.

The [Simplicity SDK 2025.6.3 license](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/License.txt)
lists Zlib for `platform/radio/rail_lib/autogen/librail_release`. The
[IM48-U build](evidence/install.md#compose-and-the-lab-panel) linked
`librail_efr32xg24_gcc_release.a` there. Its map also shows 12 bytes
of `sl_openthread_init` in .text at 0x08011e88 from
`protocol/openthread/libs/libsl_openthread_cm33_gcc.a(sl_openthread.o)`.
That archive falls under the SDK's default library terms. OpenThread's
BSD license alone does not cover it.

The [ot-efr32 comparison](evidence/ot-efr32.md) on 2026-12-29 removed
that archive dependency. Both the SLZB build and the upstream reference
board still linked Silicon Labs crash handling and queue code supplied
under the MSLA. Sections 4.2.5 and 5.4 remain relevant to distribution
of the compiled application. Keep the same release restrictions for both builds.

The [Silicon Labs MSLA](https://www.silabs.com/about-us/legal/master-software-license-agreement)
(version 20260804, reviewed 2026-12-28) sections 1, 4.1.6 and 4.2.5
allow specific distribution of integrated object code to end users for
authorized applications. Sections 5.1.2 and 5.4 preserve the library and
require enforceable limits on use, copying, modification, resale,
marketing, sublicensing, redistribution, reverse engineering and
decompilation. Sections 7.3–7.4 require downstream protections for closed
components. Sections 8 and 9 cover modified open source and third-party
terms. An Apache notice on the project cannot impose those conditions.

Before offering a prebuilt IM48-U download, confirm the applicable
agreement and whether free alpha users qualify as end users for this
SLZB application. Confirm the delivery mechanism and required end-user
terms with Silicon Labs. A candidate is a board-specific download with
terms accepted before delivery. Check the complete SDK, OpenThread and
toolchain notices for that exact binary. Keep the vendor code separate
from the project's open-source grant. No approval for unrestricted
GitHub distribution has been established.
