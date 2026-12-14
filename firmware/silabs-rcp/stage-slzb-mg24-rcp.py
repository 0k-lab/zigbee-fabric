"""Stage an OpenThread RCP for an SLZB-06Mg24 board profile."""

import argparse
from pathlib import Path
from shutil import copyfile


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("profile", choices=("im40", "im48", "im48-u"))
parser.add_argument("sdk", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()

source = args.sdk / "protocol/openthread/sample-apps/ot-ncp"
args.output.mkdir(parents=True, exist_ok=True)
for name in ("app.c", "app.h", "README-OT-RCP.md"):
    copyfile(source / name, args.output / name)
copyfile(
    Path(__file__).with_name("smhub-nvm-wrapper.c"),
    args.output / "volatile-nvm-wrapper.c",
)
copyfile(
    Path(__file__).with_name("smhub-volatile-nvm.c"),
    args.output / "volatile-nvm.c",
)

package = "im48" if args.profile == "im48-u" else args.profile
is_u = args.profile == "im48-u"
driver = "usart" if package == "im40" else "eusart"
driver_upper = driver.upper()
project_name = "slzb-mg24u-rcp-im48" if is_u else f"slzb-mg24-rcp-{package}"
project = (source / "ot-rcp.slcp").read_text()
project = project.replace("project_name: ot-rcp", f"project_name: {project_name}")

serial_components = """  - id: iostream_usart
    instance:
      - vcom
    condition:
      - device_series_2
  - id: iostream_eusart
    instance:
      - vcom
    condition:
      - device_series_3
"""
selected_component = f"""  - id: iostream_{driver}
    instance:
      - vcom
"""
assert project.count(serial_components) == 1
project = project.replace(serial_components, selected_component)
project = project.replace("  - name: SL_BOARD_ENABLE_VCOM\n    value: 1\n", "")
if not is_u:
    project = project.replace(
        f"  - name: SL_IOSTREAM_{driver_upper}_VCOM_BAUDRATE\n    value: 460800",
        f"  - name: SL_IOSTREAM_{driver_upper}_VCOM_BAUDRATE\n    value: 115200",
    )
    flow_control = (
        "usartHwFlowControlNone"
        if driver == "usart"
        else "SL_IOSTREAM_EUSART_UART_FLOW_CTRL_NONE"
    )
    old_flow_control = (
        "usartHwFlowControlCtsAndRts"
        if driver == "usart"
        else "SL_IOSTREAM_EUSART_UART_FLOW_CTRL_CTS_RTS"
    )
    project = project.replace(
        f"  - name: SL_IOSTREAM_{driver_upper}_VCOM_FLOW_CONTROL_TYPE\n"
        f"    value: {old_flow_control}",
        f"  - name: SL_IOSTREAM_{driver_upper}_VCOM_FLOW_CONTROL_TYPE\n"
        f"    value: {flow_control}",
    )
project = project.replace(
    "source:\n  - path: app.c",
    "source:\n"
    "  - path: app.c\n"
    "  - path: volatile-nvm-wrapper.c\n"
    "  - path: volatile-nvm.c",
)
project = project.replace(
    "\ntag:\n",
    "\ntoolchain_settings:\n"
    "  - option: gcc_linker_option\n"
    "    value: \"-Wl,--wrap=nvm3_initDefault\"\n\n"
    "tag:\n",
)

prefix = f"SL_IOSTREAM_{driver_upper}_VCOM"
defines = {
    f"{prefix}_PERIPHERAL": f"{driver_upper}0",
    f"{prefix}_PERIPHERAL_NO": 0,
    f"{prefix}_TX_PORT": "SL_GPIO_PORT_A",
    f"{prefix}_TX_PIN": 5,
    f"{prefix}_RX_PORT": "SL_GPIO_PORT_A",
    f"{prefix}_RX_PIN": 6,
    "SL_CLOCK_MANAGER_HFXO_EN": 1,
    "SL_CLOCK_MANAGER_HFXO_CTUNE": 140,
    "SL_CLOCK_MANAGER_HFXO_FREQ": 39000000,
    "SL_CLOCK_MANAGER_DEFAULT_HF_CLOCK_SOURCE": (
        "SL_CLOCK_MANAGER_DEFAULT_HF_CLOCK_SOURCE_HFXO"
    ),
}
if is_u:
    defines.update(
        {
            f"{prefix}_CTS_PORT": "SL_GPIO_PORT_B",
            f"{prefix}_CTS_PIN": 1,
            f"{prefix}_RTS_PORT": "SL_GPIO_PORT_B",
            f"{prefix}_RTS_PIN": 0,
        }
    )
definitions = "\n".join(
    f"  - name: {key}\n    value: {value}" for key, value in defines.items()
)
assert project.count("\ninclude:\n") == 1
project = project.replace("\ninclude:\n", f"\ndefine:\n{definitions}\n\ninclude:\n")
(args.output / f"{project_name}.slcp").write_text(project)
