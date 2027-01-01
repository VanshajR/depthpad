"""Rust board tables for the RongYuan RY5088 protocol, from HallJoy's protocol headers
(see rongyuan_boards.py)."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from paths import ANALOGSENSE_JS, CORE, HALLJOY, HALLJOY_SRC, REPO  # noqa: E402,F401
import json, re

from rongyuan_boards import HEADER, boards, snapshot_boards, slots  # noqa: E402

HJ = HALLJOY
OUT = os.path.join(CORE, "src", "protocols", "halljoy", "rongyuan_tables.rs")
profiles = boards()
header = open(HEADER, encoding="utf8").read()
aliases = [tuple(int(v) for v in a.split(",")) for a in
           re.findall(r"\{(\d+,\d+,\d+,\d+,\d+,\d+)\}", header[header.index("kUsbAliases"):header.index("inline const Model* Find")])]


lines = ["//! Generated from HallJoy's rongyuan_stream_protocol.h and rongyuan_snapshot_protocol.h (AGPL-3.0). Do not edit.",
         "//! Each board: firmware board number, USB IDs, product name, full travel (µm), whether its",
         "//! travel units must come from the keyboard, and its key matrix (slot, analog code).",
         "", "use super::rongyuan::Board;", "", "pub const BOARDS: &[Board] = &["]
for p in profiles:
    keys = ", ".join(f"({s}, {k})" for s, k in slots(p["matrix"]))
    lines.append(f'    Board {{ board: {p["board"]}, vid: 0x{p["vid"]:04X}, pid: 0x{p["pid"]:04X}, product: "{p["product"]}", '
                 f'range_um: {p["range_um"]}, precision_enum: {str(p["precision_enum"]).lower()}, keys: &[{keys}] }},')
lines += ["];", "", "/// Other USB IDs a board is sold under: (board, vid, pid) -> (vid, pid, board) of its entry.",
          "pub const ALIASES: &[((u32, u16, u16), (u16, u16, u32))] = &["]
lines += [f"    (({a[0]}, 0x{a[1]:04X}, 0x{a[2]:04X}), (0x{a[3]:04X}, 0x{a[4]:04X}, {a[5]}))," for a in aliases]
lines += ["];", ""]
lines[-1:] = ["/// Boards read by polled pages (see rongyuan.rs).", "pub const SNAPSHOT: &[Board] = &["]
for p in snapshot_boards():
    keys = ", ".join(f"({s}, {k})" for s, k in slots(p["matrix"]))
    lines.append(f'    Board {{ board: {p["board"]}, vid: 0x{p["vid"]:04X}, pid: 0x{p["pid"]:04X}, product: "{p["product"]}", '
                 f'range_um: {p["range_um"]}, precision_enum: false, keys: &[{keys}] }},')
lines += ["];", ""]
open(OUT, "w", encoding="utf8", newline="\n").write("\n".join(lines))
print(len(profiles), "boards,", len(aliases), "aliases")

# ------------------------------------------------------------------ Attack Shark (polled pages)
shark = open(HJ + r"\src\HallJoyProject\HallJoy\attackshark_pro_native_model.h", encoding="utf8").read()
rows = re.findall(r'\{(\d+),0x([0-9a-f]+),(\d+),L"([^"]+)",\s*\{([\d,]+)\},\s*\{([\d,]+)\}\}', shark)
assert len(rows) == 37, len(rows)
out = ["", "/// Attack Shark boards (read by polling): board, product ID, Fn slot, factory key per slot.",
       "pub const SHARK: &[(u32, u16, u8, &[(u8, u16)])] = &["]
for board, pid, fn_slot, name, factory, _fn in rows:
    f = [int(v) for v in factory.split(",")]
    assert len(f) == 128
    keys = ", ".join(f"({s}, {c})" for s, c in enumerate(f) if c)
    out.append(f"    ({board}, 0x{int(pid, 16):04X}, {fn_slot}, &[{keys}]), // {name}")
out += ["];", ""]
open(OUT, "a", encoding="utf8", newline="\n").write("\n".join(out))
print(len(rows), "Attack Shark boards")
