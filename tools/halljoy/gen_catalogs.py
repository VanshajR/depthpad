"""Key tables of HallJoy's single-board protocols (Corsair, Logitech, MelGeek, Neo65, AULA HERO, LANGTU,
EPOMAKER Magcore, Keychron) -> protocols/halljoy/catalogs.rs."""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from paths import CORE, HALLJOY  # noqa: E402

RUST = os.path.join(HALLJOY, "src", "HallJoyRust")


def read(path):
    return open(os.path.join(RUST, *path.split("/")), encoding="utf8").read().strip()


def nums(s):
    return [int(v, 0) for v in re.findall(r"0x[0-9a-fA-F]+|\d+", s)]


def array(name, ty, values):
    return f"pub static {name}: [{ty}; {len(values)}] = {values};"


k70, vanguard = read("catalog/k70_catalog.rs"), read("catalog/vanguard_catalog.rs")
out = ["//! Generated from HallJoy's catalogs (AGPL-3.0) by tools/halljoy/gen_catalogs.py. Do not edit.", "",
       "use super::corsair::{K70Layout, VanguardLayout};", "use super::hero::Hero;", "use super::keychron::Board;", ""]
out += [k70.replace("static LAYOUTS: &[Layout]", "pub static K70: &[K70Layout]").replace("Layout { region", "K70Layout { region")
        .replace("static CURVES", "pub static K70_CURVES")]
out += [vanguard.replace("static LAYOUTS: &[Layout]", "pub static VANGUARD: &[VanguardLayout]").replace("Layout { id", "VanguardLayout { id")
        .replace("static CURVES", "pub static VANGUARD_CURVES")]
out += [read("catalog/hero_catalog.rs").replace("static MODELS: &[Model]", "pub static HEROES: &[Hero]")
        .replace("Model { uuid", "Hero { uuid")]
rapid = nums(read("catalog/logitech_rapid_map.rs"))
assert len(rapid) == 256
g512 = read("src/logitech_g512x.rs")
g512_map = [0] * 256
for slot, hid in re.findall(r'\((0x[0-9a-f]+), (0x[0-9a-f]+), "', g512):
    g512_map[int(slot, 16)] = int(hid, 16)
g512_map[0x27], g512_map[0x54] = 0x64, 0x32  # ISO_ONLY
assert "(0x27, ISO_KEY), (0x54, 0x32)" in g512 and sum(1 for v in g512_map if v) == 83
melgeek = nums(read("catalog/melgeek_map.rs"))
assert len(melgeek) == 68
neo = re.findall(r"static (ANSI|ISO): \[u16; SLOTS\] = \[([^\]]*)\]", read("catalog/neo65_catalog.rs"))
boom = nums(read("catalog/boom68_slots.rs"))
assert len(boom) == 128
channels = [(int(r), int(c), int(h, 16)) for r, c, h in re.findall(r"row: (\d+), column: (\d+), hid: (0x\w+) \}", read("src/magcore87_hid.rs"))]
assert len(channels) == 88
witmod = read("catalog/witmod_factory.rs") + "\n" + read("catalog/nd75_factory.rs")
out += [array("RAPID", "u16", rapid), array("G512X", "u16", g512_map), array("MADE68", "u16", melgeek)]
out += [array(f"NEO65_{n}", "u16", nums(v)) for n, v in neo]
out += [array("BOOM68", "u16", boom), "/// (row, column, analog code)", array("MAGCORE87", "(u8, u8, u16)", channels)]
out += [f"pub static WITMOD_{n}: [u8; 132] = [{v}];" for n, v in re.findall(r"const (\w+)_FACTORY: \[u8; 132\] = \[([^\]]*)\]", witmod)
        if n != "NA87"]
keychron = read("catalog/keychron_catalog.rs")
out += [m.replace("static MAP_", "static KEYCHRON_") for m in re.findall(r"static MAP_\d+: &\[u16\] = &\[[^\]]*\];", keychron)]
out.append("pub static KEYCHRON: &[Board] = &[")
for vid, pid, rows, cols, far, n, name in re.findall(
        r'id: \((\d+), (\d+)\), rows: (\d+), columns: (\d+), far_only: (\w+), hids: MAP_(\d+), layout: "([^"]+)"', keychron):
    out.append(f"    // {name}")
    out.append(f"    Board {{ id: (0x{int(vid):04X}, 0x{int(pid):04X}), rows: {rows}, columns: {cols}, far_only: {far}, hids: KEYCHRON_{n} }},")
out += ["];", ""]
open(os.path.join(CORE, "src", "protocols", "halljoy", "catalogs.rs"), "w", encoding="utf8", newline="\n").write("\n".join(out))
print("catalogs.rs written")
