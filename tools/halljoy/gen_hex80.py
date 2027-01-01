"""Rust model table for the Hex80 (ATK / MADLIONS, QMK raw HID) protocol, from HallJoy's
hex80_protocol.h and generated/atk_hex80_family.h."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from paths import ANALOGSENSE_JS, CORE, HALLJOY, HALLJOY_SRC, REPO  # noqa: E402,F401
import re

HJ = HALLJOY_SRC
OUT = os.path.join(CORE, "src", "protocols", "halljoy", "hex80_tables.rs")
text = open(HJ + r"\hex80_protocol.h", encoding="utf8").read() + open(HJ + r"\generated\atk_hex80_family.h", encoding="utf8").read()


def array(name):
    m = re.search(r"std::array<std::uint16_t, *\w+> " + name + r"\{\{(.*?)\}\};", text, re.S)
    body = re.sub(r"//[^\n]*", "", m.group(1))
    return [int(v, 0) for v in re.findall(r"0x[0-9a-fA-F]+|\d+", body)]


models = []
for m in re.finditer(r'inline constexpr Model (\w+)\{\s*L"([^"]+)",\s*"([^"]+)",\s*(\w+)\.data\(\),\s*\w+\.size\(\),\s*(\w+),\s*(\w+)\.data\(\),\s*(\d+),\s*(\w+),\s*(true|false)(?:,\s*(\d+))?\s*\};', text):
    _, name, product, pids, slots, slot_map, fixed, deadzone, finish, fallback = m.groups()
    pid_list = array(pids)
    slot_list = array(slot_map)
    slots = len(slot_list) if not slots.isdigit() else int(slots)
    if slots < len(slot_list):
        slot_list = slot_list[:slots]
    deadzone = 8 if deadzone == "kRawDeadzone" else int(deadzone)
    models.append((name, product, pid_list, slots, slot_list, int(fixed), deadzone, finish == "true", int(fallback or 0)))
# the RS8 Air is only in HallJoy's Rust sources
rust = open(os.path.join(HALLJOY, "src", "HallJoyRust", "src", "vendor_hid.rs"), encoding="utf8").read()
rs8_pid = int(re.search(r"RS8_USB: \(u16, u16\) = \(0x373b, 0x(\w+)\)", rust).group(1), 16)
rs8 = [int(v) for v in re.findall(r"\d+", re.search(r"RS8_KEYS: \[u16; 102\] = \[(.*?)\];", rust, re.S).group(1))]
m = re.search(r"static RS8: HexModel = HexModel \{\s*keys: &RS8_KEYS, maximum: (\d+), zone: (\d+), fallback: (\d+), recover: false", rust)
assert len(rs8) == 102
models.append(("ATK RS8 Air", "ATK-RS8AIR", [rs8_pid], 102, rs8, int(m.group(1)), int(m.group(2)), False, int(m.group(3))))
assert len(models) == 19, len(models)

lines = ["//! Generated from HallJoy's hex80_protocol.h and generated/atk_hex80_family.h (AGPL-3.0). Do not edit.",
         "", "use super::hex80::Model;", "", "pub const MODELS: &[Model] = &["]
for name, product, pids, slots, slot_list, fixed, deadzone, finish, fallback in models:
    keys = ", ".join(str(v) for v in slot_list)
    lines.append(f'    // {name}')
    lines.append(f'    Model {{ product: "{product}", pids: &[{", ".join(f"0x{p:04X}" for p in pids)}], '
                 f'fixed_max: {fixed}, fallback_max: {fallback}, deadzone: {deadzone}, calibration_finish: {str(finish).lower()}, slots: &[{keys}] }},')
lines += ["];", ""]
open(OUT, "w", encoding="utf8", newline="\n").write("\n".join(lines))
print(len(models), "models:", [(m[1], len(m[2])) for m in models])
