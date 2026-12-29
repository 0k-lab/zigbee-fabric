# MG24 radio distribution with ot-efr32

**Compiled and linked, 2026-12-29.** Keep the [current radio recipe](../radios.md#prepare-the-mg24-application).
The alternative removes the prebuilt OpenThread library from the link.
Both builds below still contain code explicitly covered by the
[Silicon Labs MSLA](https://www.silabs.com/about-us/legal/master-software-license-agreement).
The switch alone cannot establish unrestricted redistribution. The next
decision needs confirmation of the permitted delivery channel for the
finished application and the terms for owners of third-party hardware.
See [radio distribution](../licenses.md#mg24). No firmware was installed.

## Evidence from flash sections

Checked the final linker maps after section garbage collection, then the
source headers for the contributing objects. Addresses below are for this
build only. Source links and MSLA version 20260804 checked 2026-12-29.

| Symbol | SLZB IM48-U | BRD4186C control | Origin |
| --- | --- | --- | --- |
| `sl_openthread_init` | 0x08019e84 | 0x08012dd6 | [Upstream weak implementation](https://github.com/openthread/ot-efr32/blob/fdfb8f0ea174172e53750f473147466eae5435ed/src/src/system.c#L118-L121), 2 bytes |
| `sl_ot_crash_handler_init` | 0x0800cab0 | 0x08005dc8 | [Crash handler](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/protocol/openthread/src/legacy_hal/crash_handler.c), LicenseRef-MSLA |
| `queueInit` | 0x08019ed4 | 0x08012e18 | [Circular queue](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/util/silicon_labs/silabs_core/queue/circular_queue.c), MSLA source |
| `bootloader_init` | 0x080069b4 | absent | [Bootloader interface](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/platform/bootloader/api/btl_interface.c), MSLA source |

Neither map contained `libsl_openthread`. The U build used the Zlib
[release RAIL library](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/License.txt).
The unmodified [UART project](https://github.com/openthread/ot-efr32/blob/fdfb8f0ea174172e53750f473147466eae5435ed/third_party/silabs/slc/platform_projects/openthread-efr32-rcp-uart.slcp)
requests the crash handler and the [platform core](https://github.com/SiliconLabs/simplicity_sdk/blob/842ee761bef215971efedffca91a029e6fd164e6/protocol/openthread/component/ot_platform_abstraction_core.slcc)
requires the circular queue. Both source files and that component definition
also match the upstream [2025.6.1 pin](https://github.com/SiliconLabs/simplicity_sdk/tree/4c4c7151c8a5953a6afc1e926c0bbb9e4e1893de)
byte for byte. Both builds used **2025.6.3** to compare with our existing kit.
The header check establishes remaining dependencies. A full license inventory remains open.

## Application file

The SLZB project used EUSART0, 460800 RTS/CTS, TX PA5, RX PA6, CTS PB1,
RTS PB0, CTUNE 140 and our RAM-backed NVM3 initialization. The generic PTI
and EUSART headers warned about unconfigured peripherals. Checked the
EUSART compiler definitions and generated baud and flow settings. The map
includes `__wrap_nvm3_initDefault` and `smhub_use_volatile_nvm`.

The first GBL contained local source paths. Rebuilding with the prefix
map below removed them. The [existing file readers](../../firmware/silabs-rcp/verify-slzb-mg24-rcp.py)
checked CRC and equality of both S-record address maps and the two GBL
program segments. The 135,280-byte GBL contained 135,192 program bytes in
[0x08006000, 0x08027028) with erase end 0x08028000. SHA-256
`e43d315ab34141e7a56e269a01964077bea9489b5c1ae97a21958c9b7d69bd61`.

A second build in a separate directory produced an identical GBL.

The embedded version begins with `OPENTHREAD/fdfb8f0`. Both the paired
OTA header generator and [running version check](../../firmware/esp32-slzb/main/mg24.c)
expect `SL-OPENTHREAD/`. Keep the image out of paired updates. Spinel
compatibility, NVM behavior, sleepy children and recovery remain untested.

## Reproduction

Use an empty private working directory, Fabric `c8b878f` at `$fabric`,
Darwin 27.3 arm64, Arm GNU 12.2.Rel1, Commander 1v16p4b1564, Python 3.12.16,
Jinja2 3.1.6, PyYAML 6.0.3, CMake 3.31.10 and Ninja 1.11.1.4.
Only SLC generation ran on Linux arm64, using the [offline tool environment](install.md#u-release-kit-and-dependency-sources)
with SLC 6.0.22, JRE 21.0.6 and the Linux tool paths in `ARM_GCC_DIR`,
`PYTHON_TOOL` and `ZAP_TOOL`. The SLC wrapper maps the working directory
into the container. Set `SISDK` to the 2025.6.3 SDK with its actual release RAIL archive.

```sh
git init upstream
git -C upstream remote add origin https://github.com/openthread/ot-efr32.git
git -C upstream fetch --depth=1 origin fdfb8f0ea174172e53750f473147466eae5435ed
git -C upstream checkout --detach FETCH_HEAD
git -C upstream submodule update --init --depth=1 openthread
git -C upstream/openthread submodule update --init --depth=1 third_party/mbedtls/repo
cp -cR "$SISDK"/. upstream/third_party/silabs/simplicity_sdk/
set -eu
export SOURCE_DATE_EPOCH=1798526065
export CFLAGS="-ffile-prefix-map=$PWD=." CXXFLAGS="-ffile-prefix-map=$PWD=."
sdk="$PWD/upstream/third_party/silabs/simplicity_sdk"
slcdir="$PWD/upstream/third_party/silabs/slc"
app=openthread-efr32-rcp-uart
python3 -IB "$fabric/firmware/silabs-rcp/stage-slzb-mg24-rcp.py" im48-u "$sdk" reference
python3 - <<'PY'
from pathlib import Path
base = Path('upstream/third_party/silabs/slc/platform_projects/openthread-efr32-rcp-uart.slcp').read_text()
pilot = Path('reference/slzb-mg24u-rcp-im48.slcp').read_text()
settings = pilot.split('\ndefine:\n')[1].split('\ninclude:\n')[0]
base = base[:base.index('  - id: iostream_usart')] + '''  - id: iostream_eusart
    instance:
      - vcom
  - id: bootloader_interface
''' + base[base.index('  - id: rail_util_pti'):]
base = base.replace('  - name: SL_BOARD_ENABLE_VCOM\n    value: 1\n','')
base = base.replace('\ndefine:\n','\ndefine:\n'+settings.rstrip()+'\n')
Path('openthread-efr32-rcp-uart.slcp').write_text(base)
PY

generate_platform() {
    slc generate "$1" --sdk-package-path="$sdk,$PWD/upstream" --with "$2" \
      --project-name="$app" --no-copy --output-type=makefile \
      --export-templates="$slcdir/exporter_templates/yaml" --export-destination="$PWD/$3" \
      --toolchain toolchain_gcc --toolchain-locations="gcc:$ARM_GCC_DIR" \
      --tool-path="$PYTHON_TOOL" --tool-path="$ZAP_TOOL" --no-daemon --no-cache --ignore-slt
    python3 upstream/script/generate_cmake.py "$3/$app.Makefile" "$3"
}
generate_platform "$PWD/$app.slcp" EFR32MG24A020F1024IM48 generated
generate_platform "$slcdir/platform_projects/$app.slcp" brd4186c control
cat >> generated/CMakeLists.txt <<'END'

target_sources(openthread-efr32-rcp-uart PRIVATE
  "${CMAKE_CURRENT_SOURCE_DIR}/../reference/volatile-nvm-wrapper.c"
  "${CMAKE_CURRENT_SOURCE_DIR}/../reference/volatile-nvm.c")
target_link_options(ot-rcp PRIVATE -Wl,--wrap=nvm3_initDefault)
END

link_radio() {
    cmake -S upstream -B "$3" -GNinja -DOT_PLATFORM_LIB_DIR="$PWD/$1" \
      -DOT_FTD=OFF -DOT_MTD=OFF -DOT_RCP=ON -DOT_APP_CLI=OFF -DOT_APP_NCP=OFF -DOT_APP_RCP=ON \
      -DOT_COMPILE_WARNING_AS_ERROR=ON -DEFR32_PLATFORM=efr32mg24 -DBOARD="$2" \
      -DCMAKE_BUILD_TYPE=Release -DOT_DIAGNOSTIC=ON -DOT_EXTERNAL_HEAP=ON -DOT_SLAAC=ON \
      -DCMAKE_TOOLCHAIN_FILE="$PWD/upstream/src/efr32mg24/arm-none-eabi.cmake" \
      -DCMAKE_EXE_LINKER_FLAGS_RELEASE="-Wl,-Map=$PWD/$3/ot-rcp.map" -DCMAKE_EXPORT_COMPILE_COMMANDS=ON
    ninja -C "$3" -j 7 ot-rcp
    grep -A1 -E '^ .text.(sl_openthread_init|sl_ot_crash_handler_init|queueInit)$' "$3/ot-rcp.map"
    if grep -F libsl_openthread "$3/ot-rcp.map"; then exit 1; fi
}
link_radio generated im48-u out
link_radio control brd4186c control-out
arm-none-eabi-objcopy -O srec out/bin/ot-rcp out/rcp.s37
commander gbl create out/rcp.gbl --app out/rcp.s37
commander gbl parse out/rcp.gbl --app out/recovered.s37
for f in rcp recovered; do
    arm-none-eabi-objcopy -I srec -O binary "out/$f.s37" "out/$f.bin"
done
cmp out/rcp.bin out/recovered.bin
shasum -a 256 out/rcp.gbl
```
