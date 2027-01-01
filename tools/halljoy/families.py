"""The keyboard families ported from HallJoy: driver, USB match, a typical layout, and the boards
(variants) with the firmware names HallJoy's identity catalogue (generated/layout_pipeline/
identities.h) and protocol code give for them."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from paths import ANALOGSENSE_JS, CORE, HALLJOY, HALLJOY_SRC, REPO  # noqa: E402,F401


def usb(vid=None, pid=None, page=None, usage=None, interface=None):
    m = {}
    if vid:
        m["vid"] = vid
    if pid:
        m["pid"] = pid
    if page:
        m["usage_page"] = page
    if usage:
        m["usage"] = usage
    if interface is not None:
        m["interface"] = interface
    return m


def _rust(path):
    return open(os.path.join(HALLJOY, "src", "HallJoyRust", *path.split("/")), encoding="utf8").read()


def _rects(src):
    """A Rust `(.., usage, "label", [x, y, w, h])` key list (46 px pitch) as layout keys."""
    import re
    keys = []
    for code, label, rect in re.findall(r'(0x[0-9a-f]+), "((?:[^"\\]|\\.)*)", \[([\d, ]+)\]\)', src):
        x, y, w, h = (int(v) for v in rect.split(","))
        code = int(code, 16)
        q = lambda v: round(v / 46 * 4) / 4  # noqa: E731
        keys.append({"label": label.replace("\\\\", "\\"), "hid": 0x409 if code == 0xFA else code, "x": q(x), "y": q(y),
                     "w": max(q(w + 4), 1), "h": 2.0 if h > 60 else 1.0})
    # rounding to quarter keys can make neighbours overlap a little
    keys.sort(key=lambda k: (k["y"], k["x"]))
    for a, b in zip(keys, keys[1:]):
        over = a["x"] + a["w"] - b["x"]
        if a["y"] == b["y"] and over > 0:
            if a["w"] > 1:
                a["w"] -= over
            else:
                b["x"] += over
    for tall in (k for k in keys if k["h"] == 2):
        for k in keys:
            over = k["x"] + k["w"] - tall["x"]
            if k["y"] == tall["y"] + 1 and k["x"] < tall["x"] and over > 0:
                tall["x"] += over
                tall["w"] -= over
    return keys


def _k617(iso_codes):
    """A 60% ISO drawing from sensor positions (HallJoy's own K617 ISO / ABNT2 drawings are in its UI code)."""
    from gen import matrix_layout
    keys = matrix_layout({divmod(i, 22): (0x409 if c == 0xFA else c) for i, c in enumerate(iso_codes) if c})
    for y in {k["y"] for k in keys}:  # the last key of a row reaches the edge
        last = max((k for k in keys if k["y"] == y), key=lambda k: k["x"])
        last["w"] = 15 - last["x"]
    assert all(k["w"] >= 1 for k in keys)
    return keys


def _witmod(name):
    """A drawing from the M484 boards' sensor positions, gaps closed up."""
    import re
    from gen import matrix_layout
    m = re.search(r"%s_FACTORY: \[u8; 132\] = \[([^\]]*)\]" % name, _rust("catalog/nd75_factory.rs")).group(1)
    return matrix_layout({divmod(i, 22): (0x409 if c == 0xFA else c) for i, c in enumerate(map(int, m.split(","))) if c})


def _w669_map(n):
    import re
    return [int(v) for v in re.search(r"static MAP_%d: Matrix = \[([^\]]*)\]" % n, _rust("catalog/w669_catalog.rs")).group(1).split(",")]


def _k617_uk():
    m = _w669_map(7)
    m[100] = 0
    return m


FAMILIES = [
    {
        "id": "aula-win-he", "name": "AULA WIN / Redragon / IROK HE keyboard", "vendor": "AULA", "driver": "aula-w669",
        # HallJoy finds these by their vendor collection alone; the brands use different USB IDs
        "usb": [usb(page="FF1B", usage="0091")],
        "layout": "Aula WIN 68 HE Standard ANSI",
        "variants": [
            {"name": "AULA WIN 60 HE", "layout": "Aula WIN 60 HE Standard ANSI",
             "identity": ["SI2825HEARGB", "SI2825KRT12HEARGB", "SI2825KR-AHEARGB", "SI2825KZHEARGB"]},
            {"name": "AULA WIN 68 HE", "layout": "Aula WIN 68 HE Standard ANSI",
             "identity": ["SI2828HEARGB", "SI2828KZHEARGB"]},
            {"name": "AULA KP-TE153", "layout": "Aula KP-TE153 ISO", "identity": ["SI2851UKKZHEARGB"]},
            {"name": "Redragon K673 HE (US)", "vendor": "Redragon", "layout": "Redragon K673WB-RGB-M ANSI",
             "identity": ["7272USHEXYXK673JCARGB"]},
            {"name": "Redragon K673 HE (UK)", "vendor": "Redragon", "layout": "Redragon K673RGB-M ISO",
             "identity": ["7272UKHEXYXBJCARGB"]},
            {"name": "Redragon K673 HE (BR)", "vendor": "Redragon", "layout": "Redragon K673RGB-M ABNT2",
             "identity": ["7272BRHEXYXK673JCARGB"]},
            {"name": "Redragon K686 HE (US)", "vendor": "Redragon", "layout": "Redragon K686BG-RGB-M ANSI",
             "identity": ["7431USHEXYXK686JCARGB"]},
            {"name": "Redragon K686 HE (BR)", "vendor": "Redragon", "layout": "Redragon K686BG-RGB-M ISO",
             "identity": ["7431BRHEXYXJCARGB"]},
            {"name": "Redragon K686 HE (UK)", "vendor": "Redragon", "layout": "Redragon K686RGB-M ISO",
             "identity": ["7431UKHEXYXBJCARGB"]},
            {"name": "Redragon K617 HE", "vendor": "Redragon", "layout": "Redragon K617 HE ANSI",
             "identity": ["7153USHEXYXCPARGB", "7153USHEXYXACPARGB", "7153USHEXYXX6GTCPARGB", "7153USHEDC546CPARGB",
                          "7153USHEXYXJCARGB"]},
            {"name": "Redragon K617 HE (UK)", "vendor": "Redragon", "layout": _k617(_k617_uk()), "identity": ["7153UKHEXYXCPARGB"]},
            {"name": "Redragon K617 HE (BR)", "vendor": "Redragon", "layout": _k617(_w669_map(7)), "identity": ["7153BRHEXYXCPARGB"]},
            {"name": "Redragon K552-M HE (US)", "vendor": "Redragon", "layout": "Redragon K552-M ANSI",
             "identity": ["7295USHEXYXJCARGB"]},
            {"name": "Redragon K552-M HE (UK)", "vendor": "Redragon", "layout": "Redragon K552-M ISO",
             "identity": ["7295UKHEXYXK552JCARGB", "7295UKHEXYXXK552JCARGB"]},
            {"name": "Redragon K552-M HE (BR)", "vendor": "Redragon", "layout": "Redragon K552-M ABNT2",
             "identity": ["7295BRHEXYXK552JCARGB"]},
            {"name": "IROK ND75", "vendor": "IROK", "layout": _witmod("ND75"), "identity": ["X86HERGB"], "travel_mm": 4.0},
            {"name": "E-YOOSO HZ-94", "vendor": "E-YOOSO", "layout": "E-YOOSO HZ-94 ANSI", "identity": ["7187_AUSXHERGB"],
             "travel_mm": 4.0},
            {"name": "ARDOR GAMING Viper", "vendor": "ARDOR GAMING", "layout": "ARDOR GAMING Viper ANSI",
             "identity": ["GK8163HERGB"], "travel_mm": 4.0},
            {"name": "Redragon K556RGB-M (BR)", "vendor": "Redragon", "layout": _rects(_rust("src/w669/dharma.rs")),
             "identity": ["7555BRHEXYXCPARGB"]},
            {"name": "IROK NA87", "vendor": "IROK", "layout": "IROK NA87 ANSI", "identity": ["GK8260HERGB"],
             "travel_mm": 4.0},
            {"id": "ajazz-ak820-max-he-rgb", "name": "AJAZZ AK820 MAX HE (wired RGB, 0416:7372)", "vendor": "AJAZZ",
             "layout": "AJAZZ AK820 MAX HE ANSI", "identity": ["SG8994HERGB"],
             "note": "The Nuvoton revision HallJoy supports, firmware V1.13.17. Key range is learned as you press."},
        ],
    },
]

# ------------------------------------------------------------------------------------- RongYuan
import json as _json, re as _re

_HJ = HALLJOY
_IDS = [(_m.group(1), _m.group(2), _m.group(3)) for _m in _re.finditer(
    r'\{"([a-z0-9-]+)", "([^"]+)", 0x[0-9A-F]+ull, L"([^"]+)"\}',
    open(_HJ + r"\src\HallJoyProject\HallJoy\generated\layout_pipeline\identities.inc", encoding="utf8").read())]


def presets(protocol):
    """Firmware name -> HallJoy layout preset, for one protocol."""
    return {product: preset for proto, product, preset in _IDS if proto == protocol}


# (brand, model) -> codes in the key matrix with no physical key.
# Zero 68: a 67-key ANSI 65% in product photos, so no F1-F12 row, ISO # or ISO backslash.
# EWEADN DEEP68 / ZAP68: sold as 68-key boards, so no F1-F12 row (not checked against photos).
_F_ROW = tuple(range(0x3A, 0x46))
_ABSENT = {
    ("XINMENG", "Zero 68"): (*_F_ROW, 0x32, 0x64),
    ("EWEADN", "DEEP68 HE"): _F_ROW,
    ("EWEADN", "ZAP68 HE"): _F_ROW,
}


def _rongyuan():
    from gen import matrix_layout
    from rongyuan_boards import boards, slots, snapshot_boards
    snapshot = snapshot_boards()
    replaced = {(p["board"], p["pid"]) for p in snapshot}
    profiles = [p for p in boards() if (p["board"], p["pid"]) not in replaced] + snapshot
    header = open(_HJ + r"\src\HallJoyProject\HallJoy\rongyuan_stream_protocol.h", encoding="utf8").read()
    aliases = [tuple(int(v) for v in a.split(",")) for a in _re.findall(r"\{(\d+,\d+,\d+,\d+,\d+,\d+)\}",
               header[header.index("kUsbAliases"):header.index("inline const Model* Find")])]
    named = {**presets("rongyuan-stream"), **presets("rongyuan-snapshot")}
    named["FUN68HE-3091"] = named["RY1B-2811"]  # HallJoy draws it as the older FUN68
    groups = {}
    for p in profiles:
        codes = {(slot % 6, slot // 6): c for slot, c in slots(p["matrix"])}
        layout = named.get(p["layout_id"])
        key = (p["brand"], p["model"], layout or tuple(sorted(codes.items())), p["range_um"])
        # keys the matrix lists but the board doesn't have, left out of the drawing
        absent = _ABSENT.get((p["brand"], p["model"]), ())
        drawn = {at: c for at, c in codes.items() if c not in absent}
        g = groups.setdefault(key, {"name": f'{p["brand"]} {p["model"]}', "vendor": p["brand"],
                                    "layout": layout or matrix_layout(drawn), "identity": [],
                                    "travel_mm": p["range_um"] / 1000})
        g["identity"].append(p["product"])
    # Attack Shark boards: polled, fixed 3.5 mm travel, matched by board number
    ident = open(_HJ + r"\src\HallJoyProject\HallJoy\attackshark_pro_layout_identity.h", encoding="utf8").read()
    consts = dict(_re.findall(r'inline constexpr wchar_t (\w+)\[\] = L"([^"]+)";', ident))
    for m in _re.finditer(r'\{(\d+),0x[0-9A-F]+ull,(L"([^"]+)"|(\w+))\}', ident):
        preset = m.group(3) or consts[m.group(4)]
        g = groups.setdefault(("shark", preset), {"name": preset.replace(" ANSI", "").replace("ATTACK SHARK", "Attack Shark"),
                                                  "vendor": "Attack Shark", "layout": preset, "identity": [],
                                                  "travel_mm": 3.5})
        g["identity"].append(f"SHARK-{m.group(1)}")
    variants = list(groups.values())
    # the same name twice (different matrices or ranges): tell them apart by board number
    for v in variants:
        if sum(1 for o in variants if o["name"] == v["name"]) > 1:
            v["id"] = _re.sub(r"[^a-z0-9]+", "-", f'{v["name"]} {v["identity"][0]}'.lower()).strip("-")
    ids = sorted({(p["vid"], p["pid"]) for p in profiles} | {(a[1], a[2]) for a in aliases})
    matches = [usb(f"{v:04X}", f"{pid:04X}", page, "0002") for v, pid in ids for page in ("FFFF", "FF00")]
    return {
        "id": "rongyuan-he", "name": "RongYuan-based HE keyboard", "vendor": "RongYuan", "driver": "rongyuan",
        "usb": matches, "travel_mm": 4.0, "layout": named["RY1B-2352"],
        "note": "Sold under many brands (EPOMAKER, MonsGeek, Akko, Attack Shark, EWEADN, AJAZZ and more). Close the maker's "
                "driver app first: it takes the keyboard's control channel.",
        "variants": variants,
    }


FAMILIES.append(_rongyuan())

# ------------------------------------------------------------------- SparkPlayJoy (AULA, GravaStar)
FAMILIES.append({
    "id": "sparkplay-he", "name": "AULA / GravaStar HE keyboard (SparkPlayJoy)", "vendor": "AULA", "driver": "sparkplay",
    "usb": [usb(v, p, "FFA0", "0001") for v, p in
            [("1CA2", "1902"), ("1CA2", "1901"), ("1CA5", "0409"), ("1CA5", "2201"), ("1CA5", "2202"), ("1CA2", "2201"),
             ("1CA4", "0101"), ("1C4F", "EE88")]],
    "travel_mm": 3.4, "layout": "Aula WIN 60 HE MAX ANSI",
    "variants": [
        {"name": "AULA WIN 60 HE MAX / PRO", "layout": "Aula WIN 60 HE MAX ANSI", "identity": ["0A021902"]},
        {"name": "AULA WIN 68 HE PRO / MAX", "layout": "Aula WIN 68 HE PRO / MAX ANSI", "identity": ["06021901"]},
        {"name": "AULA HERO 68 HE PRO", "layout": "Aula HERO 68 HE PRO ANSI", "identity": ["06050409"]},
        {"name": "GravaStar Mercury V75", "vendor": "GravaStar", "layout": "GravaStar Mercury V75 ANSI", "identity": ["16052201"]},
        {"name": "GravaStar Mercury V75 Pro", "vendor": "GravaStar", "layout": "GravaStar Mercury V75 Pro ANSI", "identity": ["16052202"]},
        {"name": "GravaStar Mercury V75 Lite", "vendor": "GravaStar", "layout": "GravaStar Mercury V75 Lite ANSI", "identity": ["2E022201"]},
        {"name": "Dark Project ALU87B", "vendor": "Dark Project", "layout": "Dark Project ALU87B Gamma ANSI", "identity": ["02040101"]},
        {"name": "IPI Cloud98", "vendor": "IPI", "layout": "IPI Cloud98 ANSI", "identity": ["CLOUD98-1C4F-EE88"]},
    ],
})

# ----------------------------------------------------------------------------- Hex80 (ATK, MADLIONS)
def _layout_keys(preset):
    return _json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "hj_layouts.json"), encoding="utf8"))[preset]["keys"]


def _hex80():
    src = open(_HJ + r"\src\HallJoyProject\HallJoy\hex80_protocol.h", encoding="utf8").read() + \
        open(_HJ + r"\src\HallJoyProject\HallJoy\generated\atk_hex80_family.h", encoding="utf8").read()
    pids = set()
    for arr in _re.findall(r"std::array<std::uint16_t, *\d+> k\w*(?:Pids|ProductIds)\{\{([^}]*)\}\}", src):
        pids |= {int(v, 16) for v in _re.findall(r"0x([0-9A-Fa-f]+)", arr)}
    groups = {}
    for product, preset in presets("hex80").items():
        g = groups.setdefault(preset, {"name": preset.replace(" ANSI", ""), "layout": preset, "identity": []})
        g["identity"].append(product)
        if preset.startswith("MADLIONS"):
            g["vendor"] = "MADLIONS"
            g["name"] = "MADLIONS MAD68 HE V2"
    rs8 = _rust("src/vendor_hid.rs")
    pids.add(int(_re.search(r"RS8_USB: \(u16, u16\) = \(0x373b, 0x(\w+)\)", rs8).group(1), 16))
    # the same key positions as the Hex80, with Menu where that has Right Win
    tkl = [dict(k, hid=0x65, label="Menu") if k["hid"] == 0xE7 else k for k in _layout_keys("ATK Hex80 ANSI")]
    groups["rs8"] = {"name": "ATK RS8 Air", "layout": tkl, "identity": ["ATK-RS8AIR"]}
    return {
        "id": "atk-he", "name": "ATK / MADLIONS HE keyboard (Hex80 protocol)", "vendor": "ATK", "driver": "hex80",
        "usb": [usb("373B", f"{p:04X}", "FF60", "0061") for p in sorted(pids)],
        "travel_mm": 3.3, "layout": "ATK Hex80 ANSI", "variants": list(groups.values()),
    }


FAMILIES.append(_hex80())

# ------------------------------------------------------------------------- IPI / Royal Kludge (BY)
def _ipi():
    groups = {}
    for product, preset in presets("ipi-addressed").items():
        vendor = "Royal Kludge" if preset.startswith("Royal Kludge") else "IPI"
        g = groups.setdefault(preset, {"name": preset.replace(" ANSI", "").replace(" ISO", " (ISO)"), "vendor": vendor,
                                       "layout": preset, "identity": []})
        if preset.startswith("Akko TAC75"):  # the RongYuan revision has the plain name
            g.update({"id": "akko-tac75-he-by", "name": "Akko TAC75 HE (IPI firmware)", "vendor": "Akko"})
        g["identity"].append(product)
    return {
        "id": "ipi-he", "name": "IPI / Royal Kludge HE keyboard", "vendor": "IPI", "driver": "ipi",
        # BY firmware: the model is told by the UUID it reports, not the USB ID
        "usb": [usb("372E", None, "FF60", "0061")],
        "travel_mm": 3.5, "layout": "IPI QBZ75 + Aurora 75 ANSI", "variants": list(groups.values()),
    }


FAMILIES.append(_ipi())


def _add_jingtai():
    """IROK / WLMOUSE / IYX / CAROTMAS (JingTai firmware): the same driver as SparkPlayJoy."""
    fam = next(f for f in FAMILIES if f["id"] == "sparkplay-he")
    tables = open(os.path.join(CORE, "src", "protocols", "halljoy", "jingtai_tables.rs"),
                  encoding="utf8").read()
    ranges, usbs = {}, set()
    for m in _re.finditer(r'identity: "([^"]+)", range_um: (\d+).*?usb: &\[([^\]]*)\]', tables):
        ranges[m.group(1)] = int(m.group(2))
        usbs |= set(_re.findall(r"\(0x([0-9A-F]{4}), 0x([0-9A-F]{4}),", m.group(3)))
    fam["usb"] += [usb(v, p, "FFA0", "0001") for v, p in sorted(usbs)]
    groups = {}
    for product, preset in presets("irok-mg75-pro").items():
        if product not in ranges:  # the Cloud98 is listed with the SparkPlayJoy boards
            continue
        travel = ranges[product] / 1000
        vendor = preset.split()[0]
        name = preset.replace(" ANSI", "") + (" (cyan switches)" if product.endswith("CYAN") else "")
        g = groups.setdefault((preset, travel), {"name": name, "vendor": vendor, "layout": preset, "identity": [],
                                                 "travel_mm": travel})
        g["identity"].append(product)
    fam["variants"] += list(groups.values())
    fam["name"] = "AULA / GravaStar / IROK HE keyboard"


_add_jingtai()

# ------------------------------------------------------------------------ SparkLink (JingTai V2)
FAMILIES.append({"id": "irok-mg75-max", "name": "IROK MG75 Max", "vendor": "IROK", "driver": "sparklink",
                 "usb": [usb("1CA6", "0529", "FFB0", "0001")], "travel_mm": 3.5, "layout": "IROK MG75 Max ANSI"})
FAMILIES.append({"id": "everglide-su75-pro", "name": "Everglide SU75 Pro", "vendor": "Everglide", "driver": "sparklink",
                 "usb": [usb("1CA6", "3002", "FFB0", "0001")], "travel_mm": 3.5, "layout": "Everglide SU75 Pro ANSI"})



def _sparklink():
    """Every keyboard on the makers' SparkLink list (and HallJoy's named ones). The key codes come
    from the keyboard; the full-size drawing is only so that every key has a place."""
    ids = [int(v) for v in _re.findall(r"\d+", _re.search(r"IDS: &\[u32\] = &\[([^\]]*)\]", _rust("catalog/sparklink_catalog.rs")).group(1))]
    assert len(ids) > 500 and 0x1CA60529 in ids
    own = {0x1CA60529, 0x1CA63002}  # have their own entries above
    return {
        "id": "sparklink-he", "name": "SparkLink HE keyboard (AULA, EWEADN, IPI, IROK and more)", "vendor": "SparkLink", "driver": "sparklink",
        "usb": [usb(f"{i >> 16:04X}", f"{i & 0xFFFF:04X}", "FFB0", "0001") for i in sorted(set(ids) - own)],
        "travel_mm": 3.5, "layout": "SteelSeries Apex Pro ANSI",
        "note": "Works from the makers' own list of SparkLink keyboards. Models Depthpad has no drawing of are shown as a full-size keyboard.",
        "variants": [
            {"name": "IPI Flash 75 PRO", "vendor": "IPI", "layout": "IPI Flash 75 PRO ANSI", "identity": ["1CA6-1A10"]},
            {"name": "Everglide SU75 Ultra / SU75 Pro V2", "vendor": "Everglide", "layout": "Everglide SU75 Pro V2 (SU75 Ultra) ANSI",
             "identity": ["1CA6-3007"]},
            {"name": "Weikav EG75 HE", "vendor": "Weikav", "layout": "Weikav EG75 HE ANSI", "identity": ["1CA6-5A01"]},
            {"name": "AULA AG75", "vendor": "AULA", "layout": "Aula AG75 ANSI",
             "identity": [f"38A6-{p}" for p in ("28DE", "28DF", "28E0", "28E1", "28F0", "28F1", "28F2")]},
        ],
    }


FAMILIES.append(_sparklink())

# ------------------------------------------------------------------------------- SteelSeries Apex
FAMILIES.append({"id": "steelseries-apex-pro", "name": "SteelSeries Apex Pro", "vendor": "SteelSeries",
                 "driver": "steelseries-apex", "usb": [usb("1038", p, "FFC0", "0001") for p in ("1610", "1614", "1640")], "travel_mm": 4.0,
                 "layout": "SteelSeries Apex Pro ANSI",
                 "note": "Needs firmware 4.16.8. Close SteelSeries GG first: it holds the keyboard's analog channel."})

FAMILIES.append({"id": "steelseries-apex-pro-tkl-gen3", "name": "SteelSeries Apex Pro TKL Gen 3", "vendor": "SteelSeries",
                 "driver": "steelseries-apex", "usb": [usb("1038", "1642", "FFC0", "0001")], "travel_mm": 4.0,
                 "layout": "SteelSeries Apex Pro TKL Gen 3 ANSI",
                 "note": "Needs firmware 1.19.7. Close SteelSeries GG first: it holds the keyboard's analog channel.",
                 "variants": [{"name": f"SteelSeries Apex Pro TKL Gen 3{n}", "layout": f"SteelSeries Apex Pro TKL Gen 3 {k}",
                               "identity": [f"APEXPROTKLGEN3-1038-1642-{k}"]} for n, k in (("", "ANSI"), (" (ISO)", "ISO"), (" (JIS)", "JIS"))]})
FAMILIES.append({"id": "steelseries-apex-pro-mini-wireless", "name": "SteelSeries Apex Pro Mini Wireless (USB cable)",
                 "vendor": "SteelSeries", "driver": "steelseries-apex", "usb": [usb("1038", "1626", "FFC0", "0001")],
                 "travel_mm": 4.0, "layout": "SteelSeries Apex Pro Mini Wireless ANSI",
                 "note": "USB cable only, firmware 3.24.1. Close SteelSeries GG first: it holds the keyboard's analog channel."})

# ----------------------------------------------------------------------------------- SayoDevice
FAMILIES.append({"id": "sayodevice-o3c", "name": "SayoDevice O3C", "vendor": "SayoDevice", "driver": "sayo",
                 "usb": [usb("8089", "0009", "FF12", "0002")], "travel_mm": 4.0, "layout": "SayoDevice O3C ANSI"})

# --------------------------------------------- Keychron / Lemokey models from HallJoy's AnalogSense copy
for _id, _name, _vid, _pid, _layout in [
    ("keychron-k4-he", "Keychron K4 HE", "3434", "0E40", "Keychron K4 HE ANSI - Imported"),
    ("keychron-k6-he", "Keychron K6 HE", "3434", "0E60", "Keychron K6 HE ANSI"),
    ("keychron-q2-he", "Keychron Q2 HE", "3434", "0B20", "Keychron Q2 HE ANSI"),
    ("keychron-q4-he", "Keychron Q4 HE", "3434", "0B40", "Keychron Q4 HE ANSI"),
    ("lemokey-p1-he-iso", "Lemokey P1 HE (ISO)", "362D", "0611", "Lemokey P1 HE ISO"),
]:
    FAMILIES.append({"id": _id, "name": _name, "vendor": _name.split()[0], "driver": "keychron",
                     "usb": [usb(_vid, _pid, "FF60", "0061")], "travel_mm": 4.0, "layout": _layout,
                     "note": "Official firmware is polled key by key, which can lag; the custom firmware at analogsense.org/firmware sends full analog reports."})


def _keychron():
    """HallJoy's other Keychrons, one entry a board; layouts of one board share its name."""
    table = _rust("catalog/keychron_catalog.rs")
    have = {(u["vid"], u["pid"]) for f in FAMILIES for u in f["usb"] if "pid" in u}
    have |= {("3434", p) for p in ("0B10", "0B11", "0B12", "0B30", "0B50", "0E20", "0E21", "0E22")} | {("362D", "0610")}
    for vid, pid, far, preset in _re.findall(r'id: \((\d+), (\d+)\).*?far_only: (\w+).*?layout: "([^"]+)"', table):
        ids = (f"{int(vid):04X}", f"{int(pid):04X}")
        if ids in have:
            continue
        base, kind = preset.rsplit(" ", 1)
        name = base if kind == "ANSI" else f"{base} ({kind})"
        note = ("Needs the custom firmware at analogsense.org/firmware: the official one doesn't send key depth." if far == "true" else
                "Official firmware is polled key by key, which can lag when several keys are held.")
        FAMILIES.append({"id": _re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-"), "name": name, "vendor": base.split()[0],
                         "driver": "keychron-stock", "usb": [usb(*ids, "FF60", "0061")],
                         "travel_mm": 3.35 if "8K" in base else 4.0, "layout": preset, "note": note})


import re as _re  # noqa: E402

_keychron()

# ------------------------------------------------------------- Corsair, Logitech, MelGeek and others
_ICUE = "Close iCUE first. Works only with the firmware version HallJoy checked; Depthpad says so if yours differs."
FAMILIES.append({"id": "corsair-k70-pro-tkl", "name": "Corsair K70 PRO TKL", "vendor": "Corsair", "driver": "corsair",
                 "usb": [dict(usb("1B1C", "2B14", interface=1), report_len=257)], "travel_mm": 4.0, "layout": "Corsair K70 PRO TKL ANSI",
                 "note": _ICUE, "variants": [
                     {"id": f"corsair-k70-pro-tkl-{k.lower()}", "name": f"Corsair K70 PRO TKL{n}", "layout": f"Corsair K70 PRO TKL {k}", "identity": [f"K70PROTKL-1B1C-2B14-{k}"]}
                     for n, k in (("", "ANSI"), (" (ISO)", "ISO"), (" (JIS)", "JIS"))]})
FAMILIES.append({"id": "corsair-vanguard-pro-96", "name": "Corsair VANGUARD PRO 96", "vendor": "Corsair", "driver": "corsair",
                 "usb": [dict(usb("1B1C", "2B0E", interface=2), report_len=1025)], "travel_mm": 4.0,
                 "layout": "Corsair VANGUARD PRO 96 ANSI", "note": _ICUE, "variants": [
                     {"id": f"corsair-vanguard-pro-96-{k.lower()}", "name": f"Corsair VANGUARD PRO 96{n}", "layout": f"Corsair VANGUARD PRO 96 {k}",
                      "identity": [f"VANGUARDPRO96-1B1C-2B0E-{k}"]}
                     for n, k in (("", "ANSI"), (" (ISO)", "ISO"), (" (JIS)", "JIS"))]})


def _g512x_iso():
    """The ISO board: a key beside a short left Shift, # left of a tall Enter."""
    keys = []
    for k in _rects(_rust("src/logitech_g512x.rs")):
        k = dict(k)
        if k["hid"] == 0xE1:
            keys.append(dict(k, hid=0x64, label="\\", x=1.25, w=1.0))
            k["w"] = 1.25
        elif k["hid"] == 0x28:  # Enter, from the row above down
            keys.append(dict(k, hid=0x32, label="#", w=1.0))
            right = k["x"] + k["w"]
            k.update(x=right - 1.25, y=k["y"] - 1, w=1.25, h=2.0)
        elif k["hid"] == 0x31:
            continue
        keys.append(k)
    return keys


_HUB = "Use the USB cable. Close G HUB if Depthpad gets no depth."
FAMILIES.append({"id": "logitech-g-pro-x2-rapid", "name": "Logitech G PRO X2 RAPID", "vendor": "Logitech", "driver": "logitech",
                 "usb": [usb("046D", "C364", p) | {"report_len": 20} for p in ("FF00", "FF43")], "travel_mm": 4.0,
                 "layout": "Logitech G PRO X2 RAPID ANSI", "note": _HUB})
FAMILIES.append({"id": "logitech-g512-x-75", "name": "Logitech G512 X 75", "vendor": "Logitech", "driver": "logitech",
                 "usb": [usb("046D", "C35F", p) | {"report_len": 20} for p in ("FF00", "FF43")], "travel_mm": 4.0,
                 "layout": _rects(_rust("src/logitech_g512x.rs")), "note": _HUB,
                 "variants": [{"name": "Logitech G512 X 75 (ISO)", "layout": _g512x_iso(), "identity": ["G512X75-046D-C35F-ISO"]}]})
FAMILIES.append({"id": "melgeek-made68-air", "name": "MelGeek MADE68 Air", "vendor": "MelGeek", "driver": "melgeek",
                 "usb": [usb("0416", "0114", "FF60", "0061")], "travel_mm": 4.6, "layout": "MelGeek MADE68 Air ANSI",
                 "note": "Use the USB cable. Depthpad switches the keyboard to live reports while it runs, and back when it stops."})
FAMILIES.append({"id": "epomaker-magcore-87", "name": "EPOMAKER Magcore 87", "vendor": "EPOMAKER", "driver": "magcore87",
                 "usb": [usb("369B", "00B0", "FF60", "0061")], "travel_mm": 4.0, "layout": "EPOMAKER Magcore 87 ANSI",
                 "note": "USB cable only. Keys are read one at a time, which can lag when several are held."})


def _neo65_iso():
    """The ANSI drawing with an ISO Enter and the key beside left Shift."""
    keys = []
    for k in _preset_keys("Neo Neo65 Sonic HE+ ANSI"):
        k = dict(k)
        if k["hid"] == 0xE1:
            keys.append(dict(k, hid=0x64, label="\\", x=k["x"] + 1.25, w=1.0))
            k["w"] = 1.25
        elif k["hid"] == 0x28:
            keys.append(dict(k, hid=0x32, label="#", w=1.0))
            right = k["x"] + k["w"]
            k.update(x=right - 1.25, y=k["y"] - 1, w=1.25, h=2.0)
        elif k["hid"] == 0x31:
            continue
        keys.append(k)
    return keys


def _preset_keys(preset):
    import json
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "hj_layouts.json")
    return json.load(open(path, encoding="utf8"))[preset]["keys"]


for _pid, _n, _l in (("EE65", "", "Neo Neo65 Sonic HE+ ANSI"), ("EF65", " (ISO)", _neo65_iso())):
    FAMILIES.append({"id": "neo65-sonic-he" + ("-iso" if _n else ""), "name": "Neo65 Sonic HE+" + _n, "vendor": "Neo",
                     "driver": "neo65", "usb": [usb("E560", _pid, "FF60", "0061")], "travel_mm": 4.0, "layout": _l})
FAMILIES.append({"id": "langtu-boom68", "name": "LANGTU BOOM68-USB", "vendor": "LANGTU", "driver": "boom68",
                 "usb": [usb("0C45", "80B5", "FF68", "0061")], "travel_mm": 3.3, "layout": "LANGTU BOOM68-USB ANSI",
                 "note": "Stock firmware 1.10 only; Depthpad checks it when connecting, which takes a few seconds."})


def _hero():
    """AULA HERO boards, told apart by the ID they report."""
    groups = {}
    for uuid, preset in _re.findall(r'uuid: (\d+), name: "([^"]+)"', _rust("catalog/hero_catalog.rs")):
        g = groups.setdefault(preset, {"name": preset.replace("Aula", "AULA").replace(" ANSI", ""), "vendor": "AULA",
                                       "layout": preset if preset in _LAYOUTS else "Aula HERO 68 HE ANSI", "identity": []})
        g["identity"].append(f"{int(uuid):012X}")
    return list(groups.values())


_LAYOUTS = __import__("json").load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "hj_layouts.json"), encoding="utf8"))
FAMILIES.append({"id": "aula-hero", "name": "AULA HERO keyboard", "vendor": "AULA", "driver": "aula-hero",
                 "usb": [usb("372E", "103E", "FF60", "0061")], "travel_mm": 3.5, "layout": "Aula HERO 99 HE ANSI",
                 "note": "Press each key all the way down once: on most of these boards Depthpad learns a key's range as it moves.",
                 "variants": _hero()})

# -------------------------------------------------------------------------------------- DrunkDeer
FAMILIES.append({
    "id": "drunkdeer", "name": "DrunkDeer keyboard", "vendor": "DrunkDeer", "driver": "drunkdeer",
    "usb": [usb("352D", None, "FF00")], "travel_mm": 3.6, "layout": "DrunkDeer A75 ANSI",
    "note": "Any DrunkDeer board; the exact model is read from the keyboard.",
    "variants": [{"name": n.replace(" ANSI", ""), "layout": n, "identity": [n]} for n in [
        "DrunkDeer A75 ANSI", "DrunkDeer A75 Pro", "DrunkDeer A75 ISO", "DrunkDeer G60 ANSI", "DrunkDeer G65 ANSI",
        "DrunkDeer G75 ANSI", "DrunkDeer G75 JIS"]] + [
        {"name": "DrunkDeer A75 Ultra", "layout": "DrunkDeer A75 ANSI", "identity": ["DrunkDeer A75 Ultra"]}],
})
FAMILIES.append({
    "id": "drunkdeer-19f5", "name": "DrunkDeer keyboard (19F5 USB ID)", "vendor": "DrunkDeer", "driver": "nuphy",
    "usb": [usb("19F5", p, "0001", "0000") for p in ("FB3E", "FB5E", "FB5C", "FB63", "FB50", "FB42", "FB7B")],
    "travel_mm": 4.0, "layout": "DrunkDeer A75 ANSI",
    "note": "DrunkDeer boards with NuPhy's USB vendor ID. Shown as an A75, whichever it is.",
})

# -------------------------------------------------- Other boards that report like NuPhy's (A0 records)
FAMILIES.append({"id": "crithit-c-lava-81-pro", "name": "CritHit C-LAVA 81 PRO", "vendor": "CritHit", "driver": "nuphy",
                 "usb": [usb("19F5", "9054", "0001", "0000", 1)], "travel_mm": 3.6, "layout": "CritHit C-LAVA 81 PRO ANSI"})
for _pid, _n, _l in [("FB3A", "", "ANSI"), ("FB52", " (BR)", "ABNT2")]:
    FAMILIES.append({"id": "redragon-otiim-k729" + ("-br" if _n else ""), "name": "Redragon Otiim K729" + _n, "vendor": "Redragon",
                     "driver": "nuphy", "usb": [usb("19F5", _pid, "0001", "0000", 1)], "travel_mm": 3.5,
                     "layout": f"Redragon Otiim Magnetic K729RGB-M {_l}",
                     "note": "Only sends depth while its analog output is switched on. That is a setting saved in the keyboard, "
                             "which Depthpad doesn't change; HallJoy can switch it on."})
FAMILIES.append({"id": "bloody-ms98-plus", "name": "Bloody MS98 Plus", "vendor": "Bloody", "driver": "nuphy",
                 "usb": [usb("1956", "BA49", p, u, 1) for p, u in
                         (("0001", "0000"), ("FF00", None), ("FF01", None), ("FFFF", None))],
                 "travel_mm": 3.5, "layout": _rects(_rust("src/bloody.rs")),
                 "note": "Only sends depth while the maker's software has switched it on."})
