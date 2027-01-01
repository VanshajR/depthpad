"""The RongYuan boards HallJoy ships, read from its compiled headers. Brand and model names come from
docs/research/rongyuan-stream/profiles.json for the boards listed there; newer ones are only in the
header, as "Brand Model"."""
import json
import os
import re

from paths import HALLJOY, HALLJOY_SRC

HEADER = os.path.join(HALLJOY_SRC, "rongyuan_stream_protocol.h")
SNAPSHOT_HEADER = os.path.join(HALLJOY_SRC, "rongyuan_snapshot_protocol.h")
PROFILES = os.path.join(HALLJOY, "docs", "research", "rongyuan-stream", "profiles.json")
# MG75S HE: its depth is read from the firmware's cache with a fenced sequence Depthpad doesn't do
SKIPPED = {1674}


def decode(m, slot):
    p = m[slot * 4:slot * 4 + 4]
    if p[0] == 0 and p[1] == 0 and p[3] == 0:
        return p[2]
    if p[0] == 10 and p[1] == 1:
        return 0x409
    return 0


def slots(matrix):
    """(slot, analog code) of every key in a factory matrix."""
    return [(s, decode(matrix, s)) for s in range(128) if decode(matrix, s)]


def boards():
    """The streaming boards, in the header's order."""
    profiles = {p["product"]: p for p in json.load(open(PROFILES, encoding="utf8"))}
    header = open(HEADER, encoding="utf8").read()
    out, seen = [], set()
    for m in re.finditer(r'\{(\d+),(\d+),(\d+),L"([^"]*)","([^"]+)",(\d+),(true|false),\{\{([\d,\s]+)\}\}\}', header):
        board, vid, pid = (int(m.group(i)) for i in (1, 2, 3))
        product = m.group(5)
        row = {"board": board, "vid": vid, "pid": pid, "product": product, "range_um": int(m.group(6)),
               "precision_enum": m.group(7) == "true", "matrix": [int(v) for v in m.group(8).split(",") if v.strip()]}
        assert len(row["matrix"]) == 512, product
        p = profiles.get(product)
        if p and p["board"] == board:
            assert all(p[k] == row[k] for k in row), product  # the header is what HallJoy ships
            row["brand"], row["model"] = p["brand"], p["model"]
        else:
            row["brand"], row["model"] = m.group(4).split(" ", 1)
        row["layout_id"] = product
        if product in seen:  # a revision under another board's name: give it its own
            row["product"] = f"RY1B-{board}"
        assert row["product"] not in seen, product
        seen.add(row["product"])
        out.append(row)
    assert len(out) == header.count(',L"'), (len(out), header.count(',L"'))
    assert set(profiles) <= seen
    return out


def snapshot_boards():
    """The boards read by polled pages."""
    text = open(SNAPSHOT_HEADER, encoding="utf8").read()
    matrices = {m.group(1): [int(v) for v in re.findall(r"\d+", m.group(2))]
                for m in re.finditer(r"Matrix (kMatrix\d+) = \{\s*\{([^}]*)\}", text)}
    default = int(re.search(r"kProductId = 0x([0-9a-fA-F]+)", text).group(1), 16)
    out = []
    for m in re.finditer(r'\{(\d+), "([^"]+)", L"(\S+) ([^"]+)", (\d+), &(kMatrix\d+)(?:, 0x([0-9a-fA-F]+))?\}', text):
        if int(m.group(1)) in SKIPPED:
            continue
        matrix = matrices[m.group(6)]
        assert len(matrix) == 512, m.group(2)
        out.append({"board": int(m.group(1)), "vid": 0x3151, "pid": int(m.group(7), 16) if m.group(7) else default,
                    "product": m.group(2), "layout_id": m.group(2), "brand": m.group(3), "model": m.group(4),
                    "range_um": int(m.group(5)), "matrix": matrix})
    assert len(out) == 7, len(out)
    return out
