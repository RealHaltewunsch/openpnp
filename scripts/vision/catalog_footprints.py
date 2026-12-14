#!/usr/bin/env python3
"""Group KiCad footprints for selecting representative Bottom Vision samples."""
import argparse
import csv
import hashlib
import re
from collections import Counter
from pathlib import Path

TOKEN = re.compile(r'"(?:\\.|[^"\\])*"|[()]|[^\s()]+')
SOT23 = re.compile(r"^(T?SOT)[- ]?23(?:[- ]?([3568]))?(?:[_-]|$)", re.I)


def sexpr(text):
    stack = [[]]
    for token in TOKEN.findall(text):
        if token == "(":
            node = []
            stack[-1].append(node)
            stack.append(node)
        elif token == ")":
            stack.pop()
        else:
            stack[-1].append(token.strip('"'))
    if len(stack) != 1 or len(stack[0]) != 1:
        raise ValueError("Invalid footprint S-expression")
    return stack[0][0]


def fields(node):
    return {entry[0]: entry[1:] for entry in node if isinstance(entry, list) and entry}


def center_pads(pads):
    if len(pads) < 3:
        return []
    x_bounds = min(p[1] for p in pads), max(p[1] for p in pads)
    y_bounds = min(p[2] for p in pads), max(p[2] for p in pads)
    margin = 0.1
    return [p for p in pads if x_bounds[0] + margin < p[1] < x_bounds[1] - margin
            and y_bounds[0] + margin < p[2] < y_bounds[1] - margin]


def fingerprint(pads):
    if not pads:
        return ""
    cx = (min(p[1] for p in pads) + max(p[1] for p in pads)) / 2
    cy = (min(p[2] for p in pads) + max(p[2] for p in pads)) / 2
    points = [(p[1] - cx, p[2] - cy, *p[3:]) for p in pads]
    variants = []
    for _ in range(4):
        variants.append(sorted((round(x * 100), round(y * 100), round(w * 100), round(h * 100),
                                round(angle % 180, 2), shape) for x, y, w, h, angle, shape in points))
        points = [(-y, x, w, h, angle + 90, shape) for x, y, w, h, angle, shape in points]
    return hashlib.sha256(repr(min(variants)).encode()).hexdigest()[:12]


def classify(name, pins, ep):
    upper = name.upper()
    if match := SOT23.match(upper):
        return f"{match[1]}-23-{match[2] or pins}{'-EP' if ep else ''}"
    if match := re.match(r"(WSON|VSON|USON|SON|TDFN|WDFN|DFN|VQFN|WQFN|QFN|LQFP|TQFP|QFP|WLCSP|CSP|BGA|LGA|TSSOP|SSOP|MSOP|HTSSOP|HSOP|SOIC|SOP)(?:[-_ ]?|$)", upper):
        return f"{match[1]}-{pins}{'-EP' if ep else ''}"
    if match := re.match(r"^(?:RES|CAP|IND|R|C|L|LED)[-_]?(01005|0201|0402|0603|0805|1206|1210|1812|2010|2512)(?:[_-]|$)", upper):
        return f"Chip-{match[1]}"
    prefix = upper.split("_", 1)[0].replace(" ", "-")
    return f"{prefix}:{pins}{'-EP' if ep else ''}"


def record(path):
    pads = []
    mechanical = 0
    for node in sexpr(path.read_text(encoding="utf-8-sig")):
        if not isinstance(node, list) or not node or node[0] != "pad":
            continue
        _, number, pad_type, shape, *params = node
        data = fields(params)
        if pad_type not in {"smd", "thru_hole", "connect"} or not number or not any(
                layer.endswith(".Cu") for layer in data.get("layers", [])):
            mechanical += 1
            continue
        x, y, *rotation = map(float, data["at"])
        w, h = map(float, data["size"])
        pads.append((number, x, y, w, h, rotation[0] if rotation else 0, shape))
    name = path.stem
    family = re.match(r"^(WSON|VSON|USON|SON|TDFN|WDFN|DFN|VQFN|WQFN|QFN|LQFP|TQFP|QFP|TSSOP|SSOP|MSOP|HTSSOP|HSOP|SOIC|SOP)", name, re.I)
    inner = center_pads(pads) if family else []
    ep = bool(inner or (family and re.search(r"(?:[_-](?:1?EP|EP\d)|[0-9]EP)", name, re.I)))
    outer = [p for p in pads if p not in inner]
    pins = len({p[0] for p in outer})
    bounds = [round(max(p[i] for p in pads) - min(p[i] for p in pads), 3) if pads else 0 for i in (1, 2)]
    return dict(footprint=name, family=classify(name, pins, ep), perimeter_pins=pins,
                ep_candidate=ep, electrical_pad_shapes=len(pads), other_pad_shapes=mechanical,
                pad_center_span_x_mm=bounds[0], pad_center_span_y_mm=bounds[1],
                pad_geometry=fingerprint(pads))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pretty", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    rows = [record(path) for path in sorted(args.pretty.glob("*.kicad_mod"))]
    if not rows:
        parser.error("No .kicad_mod files found")
    rows.sort(key=lambda row: (row["family"], row["pad_geometry"], row["footprint"]))
    with args.output.open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, fieldnames=rows[0])
        writer.writeheader()
        writer.writerows(rows)
    print(f"{len(rows)} footprints, {len({r['family'] for r in rows})} families or prefixes")
    print(Counter(r["family"] for r in rows).most_common(15))


if __name__ == "__main__":
    main()
