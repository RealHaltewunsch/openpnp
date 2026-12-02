"""Rank existing Z planes by local contrast-normalized bore-edge sharpness."""

import argparse
from collections import defaultdict
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from statistics import median

import numpy as np
from PIL import Image

ANGLES = np.arange(96) * 2 * np.pi / 96
RADIAL_PX = np.arange(-10, 10.5, 0.5)[:, None]


def sharpness(root, row):
    edge = row.get("bore")
    if edge is None or min(edge["axis_a_px"], edge["axis_b_px"]) <= 22:
        return None

    radius_a = edge["axis_a_px"] / 2 + RADIAL_PX
    radius_b = edge["axis_b_px"] / 2 + RADIAL_PX
    angle = np.deg2rad(edge["angle_deg"])
    u = radius_a * np.cos(ANGLES)
    v = radius_b * np.sin(ANGLES)
    x = edge["x_px"] + np.cos(angle) * u - np.sin(angle) * v
    y = edge["y_px"] + np.sin(angle) * u + np.cos(angle) * v
    left, top = int(np.floor(x.min())), int(np.floor(y.min()))
    right, bottom = int(np.ceil(x.max())) + 2, int(np.ceil(y.max())) + 2
    width, height = row["size_px"]
    if left < 0 or top < 0 or right > width or bottom > height:
        return None
    x -= left
    y -= top
    path = (root / row["image"]).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f"Image outside the photo tree: {path}")
    data = path.read_bytes()
    if sha256(data).hexdigest() != row["sha256"]:
        raise ValueError(f"Image hash differs from replay: {path}")
    with Image.open(BytesIO(data)) as photo:
        green = np.asarray(photo.crop((left, top, right, bottom)).convert("RGB"))[:, :, 1]

    ix, iy = x.astype(int), y.astype(int)
    dx, dy = x - ix, y - iy
    signal = ((1 - dy) * ((1 - dx) * green[iy, ix] + dx * green[iy, ix + 1])
              + dy * ((1 - dx) * green[iy + 1, ix] + dx * green[iy + 1, ix + 1]))
    wide = signal[-5:].mean(axis=0) - signal[:5].mean(axis=0)
    # A two-pixel transition carries more of the local contrast when the edge is sharp.
    narrow = np.max(signal[12:29] - signal[8:25], axis=0)
    valid = wide > 15
    if np.count_nonzero(valid) < 65:
        return None
    return float(np.median(np.clip(narrow[valid] / wide[valid], 0, 1.5)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--measurements", required=True, type=Path)
    parser.add_argument("--profile", required=True, action="append")
    args = parser.parse_args()
    root = args.root.resolve()
    per_plane = defaultdict(list)
    with args.measurements.open(encoding="utf-8") as stream:
        for line in stream:
            row = json.loads(line)
            if row["profile"] in args.profile:
                score = sharpness(root, row)
                if score is not None:
                    per_plane[row["profile"], row["nozzle"], row["requested_z_mm"]].append(score)
    profiles = defaultdict(list)
    for (profile, nozzle, z), values in sorted(per_plane.items()):
        profiles[profile, nozzle].append({"z_mm": z, "samples": len(values),
                                          "median_score": round(median(values), 4)})
    result = []
    for (profile, nozzle), planes in profiles.items():
        peak = max(row["median_score"] for row in planes)
        result.append({"profile": profile, "nozzle": nozzle, "planes": planes,
                       "candidate_z_mm": [row["z_mm"] for row in planes
                                          if row["median_score"] >= peak * 0.95]})
    print(json.dumps(result, indent=2))
    if not result:
        parser.exit(2, "No usable bore edges for the selected profiles\n")


if __name__ == "__main__":
    main()
