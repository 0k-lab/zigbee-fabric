"""Stage the stock Silicon Labs OpenThread RCP for SMHUB Essential Slot 2."""

import argparse
from pathlib import Path
from shutil import copyfile


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("sdk", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()

source = args.sdk / "protocol/openthread/sample-apps/ot-ncp"
args.output.mkdir(parents=True, exist_ok=True)
for name in ("app.c", "app.h", "README-OT-RCP.md"):
    copyfile(source / name, args.output / name)
copyfile(
    Path(__file__).with_name("smhub-nvm-wrapper.c"),
    args.output / "smhub-nvm-wrapper.c",
)
copyfile(
    Path(__file__).with_name("smhub-volatile-nvm.c"),
    args.output / "smhub-volatile-nvm.c",
)

project = (source / "ot-rcp.slcp").read_text()
project = project.replace("project_name: ot-rcp", "project_name: smhub-mg21-ot-rcp")
project = project.replace("  - name: SL_BOARD_ENABLE_VCOM\n    value: 1\n", "")
project = project.replace(
    "  - name: SL_IOSTREAM_USART_VCOM_BAUDRATE\n    value: 460800",
    "  - name: SL_IOSTREAM_USART_VCOM_BAUDRATE\n    value: 115200",
)
project = project.replace(
    "source:\n  - path: app.c",
    "source:\n  - path: app.c\n  - path: smhub-nvm-wrapper.c\n  - path: smhub-volatile-nvm.c",
)
project = project.replace(
    "\ntag:\n",
    "\ntoolchain_settings:\n"
    "  - option: gcc_linker_option\n"
    "    value: \"-Wl,--wrap=nvm3_initDefault\"\n\n"
    "tag:\n",
)

defines = {
    "SL_IOSTREAM_USART_VCOM_PERIPHERAL": "USART0",
    "SL_IOSTREAM_USART_VCOM_PERIPHERAL_NO": 0,
    "SL_IOSTREAM_USART_VCOM_TX_PORT": "SL_GPIO_PORT_A",
    "SL_IOSTREAM_USART_VCOM_TX_PIN": 6,
    "SL_IOSTREAM_USART_VCOM_RX_PORT": "SL_GPIO_PORT_A",
    "SL_IOSTREAM_USART_VCOM_RX_PIN": 5,
    "SL_IOSTREAM_USART_VCOM_CTS_PORT": "SL_GPIO_PORT_B",
    "SL_IOSTREAM_USART_VCOM_CTS_PIN": 1,
    "SL_IOSTREAM_USART_VCOM_RTS_PORT": "SL_GPIO_PORT_B",
    "SL_IOSTREAM_USART_VCOM_RTS_PIN": 0,
    "SL_CLOCK_MANAGER_HFXO_EN": 1,
    "SL_CLOCK_MANAGER_HFXO_CTUNE": 140,
    "SL_CLOCK_MANAGER_HFXO_FREQ": 38400000,
    "SL_CLOCK_MANAGER_DEFAULT_HF_CLOCK_SOURCE": (
        "SL_CLOCK_MANAGER_DEFAULT_HF_CLOCK_SOURCE_HFXO"
    ),
}
definitions = "\n".join(
    f"  - name: {key}\n    value: {value}" for key, value in defines.items()
)
assert project.count("\ninclude:\n") == 1
project = project.replace("\ninclude:\n", f"\ndefine:\n{definitions}\n\ninclude:\n")
project = project.replace(
    "\nconfiguration:\n",
    "\nconfiguration:\n"
    "  - name: SL_RAIL_UTIL_RSSI_OFFSET\n"
    "    value: -11\n",
)
(args.output / "smhub-mg21-ot-rcp.slcp").write_text(project)
