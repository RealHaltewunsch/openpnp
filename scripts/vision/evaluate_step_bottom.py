#!/usr/bin/env python3
"""Replay an orthographic STEP template against captured Bottom camera frames."""

import argparse
import csv
import json
from pathlib import Path

import cv2
import numpy as np


MODES = ("raster", "ray-front", "ray-side")
DOWNSAMPLE = 4
CROP = 832
DIRECTIONS = np.arange(4) * np.pi / 4


def gradients(image):
    blurred = cv2.GaussianBlur(image, (3, 3), 0.65)
    gx = cv2.Sobel(blurred, cv2.CV_32F, 1, 0)
    gy = cv2.Sobel(blurred, cv2.CV_32F, 0, 1)
    return gx, gy


def directional_edges(gx, gy, weights):
    _, angles = cv2.cartToPolar(gx, gy)
    return [np.ascontiguousarray(weights * np.cos(angles - direction) ** 8, dtype=np.float32)
            for direction in DIRECTIONS]


def template_maps(base, degrees, scale):
    side = int(np.ceil(np.hypot(*base.shape[:2]) * scale / DOWNSAMPLE)) + 6
    matrix = cv2.getRotationMatrix2D(tuple(np.array(base.shape[1::-1]) / 2),
                                    degrees, scale / DOWNSAMPLE)
    matrix[:, 2] += side / 2 - np.array(base.shape[1::-1]) / 2
    rotated = cv2.warpAffine(base, matrix, (side, side))
    intensity, alpha = cv2.split(rotated)
    gx, gy = gradients(intensity)
    ax, ay = gradients(alpha)
    use_outline = np.hypot(ax, ay) > 0.5
    # Compare visible internal edges and the outline independently of contrast polarity.
    dx = np.where(use_outline, ax, gx * 0.65)
    dy = np.where(use_outline, ay, gy * 0.65)
    strength = np.hypot(dx, dy)
    strength[strength < 0.10] = 0
    maps = directional_edges(dx, dy, strength)
    bounds = cv2.boundingRect((strength > 0).astype(np.uint8))
    x, y, width, height = bounds
    cropped = [np.ascontiguousarray(weights[y:y + height, x:x + width]) for weights in maps]
    normalizer = sum(float(weights.sum()) for weights in cropped)
    return cropped, (side / 2 - x, side / 2 - y), normalizer


def prepare_frame(path):
    frame = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    if frame is None:
        raise ValueError(f"Unable to read {path}")
    if min(frame.shape) < CROP:
        raise ValueError(f"{path} is too small for the {CROP}px search crop")
    y, x = ((dimension - CROP) // 2 for dimension in frame.shape)
    image = cv2.resize(frame[y:y + CROP, x:x + CROP], (CROP // DOWNSAMPLE,) * 2,
                       interpolation=cv2.INTER_AREA).astype(np.float32) / 255
    gx, gy = gradients(image)
    magnitude = np.hypot(gx, gy)
    local = cv2.GaussianBlur(magnitude, (0, 0), 3)
    weights = np.clip(magnitude / (0.25 + 2.5 * local), 0, 1)
    edges = [cv2.dilate(channel, np.ones((3, 3), np.uint8)) * 0.25 + channel * 0.75
             for channel in directional_edges(gx, gy, weights)]
    return edges, x, y


def best_match(edges, angles, scale_steps, base, cache, angle_period):
    best = None
    for angle in angles:
        for step in scale_steps:
            key = angle % angle_period, step
            if key not in cache:
                cache[key] = template_maps(base, key[0], step / 100)
            maps, (cx, cy), normalizer = cache[key]
            if any(d > e for d, e in zip(maps[0].shape, edges[0].shape)):
                continue
            response = sum(cv2.matchTemplate(edge, template, cv2.TM_CCORR)
                           for edge, template in zip(edges, maps))
            _, maximum, _, (x, y) = cv2.minMaxLoc(response)
            score = maximum / normalizer
            if best is None or score > best[0]:
                best = score, key[0], step, x + cx, y + cy
    return best


def load_bases(render_dir, part_name):
    manifest = json.loads((render_dir / "manifest.json").read_text())
    part = next(part for part in manifest["parts"] if Path(part["step"]).stem == part_name)
    bases = {}
    for entry in part["images"]:
        if entry["angle_ccw_image_deg"] != 0:
            continue
        image = cv2.imread(str(render_dir / entry["file"]), cv2.IMREAD_UNCHANGED)
        alpha = image[:, :, 3].astype(np.float32) / 255
        gray = cv2.cvtColor(image[:, :, :3], cv2.COLOR_BGR2GRAY).astype(np.float32) / 255
        x, y, width, height = cv2.boundingRect((alpha > 0).astype(np.uint8))
        radius = max(manifest["size_px"] // 2 - x, manifest["size_px"] // 2 - y,
                     x + width - manifest["size_px"] // 2, y + height - manifest["size_px"] // 2)
        center = manifest["size_px"] // 2
        crop = slice(center - radius - 4, center + radius + 4)
        bases[entry["mode"]] = cv2.merge([(gray * alpha)[crop, crop], alpha[crop, crop]])
    return bases, manifest["pixels_per_mm"]


def run(args):
    bases, render_scale = load_bases(args.renders, args.part)
    setup = json.loads((args.held / "camera-setup.json").read_text(encoding="utf-8-sig"))
    nominal = 1 / (setup["units_per_pixel_mm"]["x"] * setup["units_per_pixel_mm"]["y"]) ** 0.5
    reference_step = round(nominal / render_scale * 100)
    scale_steps = range(round(reference_step * 0.82), round(reference_step * 1.28) + 1, 8)
    angle_period = 360 // args.symmetry_order
    angle_field = f"angle_deg_mod_{angle_period}"
    caches = {mode: {} for mode in MODES}
    files = sorted(args.held.rglob("frames.jsonl"))
    if args.pick:
        files = [source for source in files if source.parent.name == f"held-{args.pick}"]
    if args.only_empty:
        files = []
    if args.empty:
        files += sorted(args.empty.rglob("frames.jsonl"))
    if not files:
        raise ValueError("No matching frames.jsonl files")
    fields = ("session", "pick", "nozzle", "image", "present", "stage", "mode", "score",
              angle_field, "pixels_per_mm", "x_px", "y_px", "machine_x_mm", "machine_y_mm",
              "machine_z_mm", "machine_c_deg", "grid_z_mm")
    with args.output.open("x", newline="") as output:
        writer = csv.DictWriter(output, fields)
        writer.writeheader()
        for source in files:
            rows = [json.loads(line) for line in source.read_text(encoding="utf-8-sig").splitlines()]
            for row in rows[::args.stride]:
                path = source.parent / row["image"]
                edges, left, top = prepare_frame(path)
                for mode in MODES:
                    cache = caches[mode]
                    coarse = best_match(edges, range(0, angle_period, 10), scale_steps,
                                        bases[mode], cache, angle_period)
                    _, angle, step, _, _ = coarse
                    refined = best_match(edges, range(angle - 7, angle + 8, 2),
                                         range(step - 5, step + 6, 2), bases[mode], cache, angle_period)
                    score, angle, step, x, y = max(coarse, refined, key=lambda match: match[0])
                    machine = row.get("reported_mm_deg") or {}
                    result = dict(
                        session=row.get("session_id"), pick=row.get("pick_id"), nozzle=row.get("nozzle_name"),
                        image=row["image"], present=row.get("part_present", row.get("state") == "held_part"),
                        stage=row.get("stage"), mode=mode, score=score,
                        pixels_per_mm=step * render_scale / 100,
                        x_px=left + DOWNSAMPLE * x, y_px=top + DOWNSAMPLE * y,
                        machine_x_mm=machine.get("x"), machine_y_mm=machine.get("y"),
                        machine_z_mm=machine.get("z"), machine_c_deg=machine.get("rotation"),
                        grid_z_mm=(row.get("offsets_mm") or {}).get("z"))
                    result[angle_field] = angle
                    writer.writerow(result)
            output.flush()
            print(source.parent.name, len(rows[::args.stride]), "frames", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--renders", type=Path, required=True)
    parser.add_argument("--part", default="SOIC-8_3.9x4.9mm_P1.27mm")
    parser.add_argument("--symmetry-order", type=int, choices=(1, 2, 4), default=2,
                        help="Equivalent rotations of the part silhouette (default: 2 for SOIC-8)")
    parser.add_argument("--held", type=Path, required=True)
    parser.add_argument("--empty", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--stride", type=int, default=1)
    subset = parser.add_mutually_exclusive_group()
    subset.add_argument("--pick", help="Limit held frames to one pick ID")
    subset.add_argument("--only-empty", action="store_true", help="Evaluate only the --empty directory")
    args = parser.parse_args()
    if args.stride < 1:
        parser.error("--stride must be positive")
    cv2.setNumThreads(1)
    run(args)


if __name__ == "__main__":
    main()
