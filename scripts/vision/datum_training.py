"""Prepare and train a five-landmark Datum PCB detector from OpenPnP RGB captures."""
import argparse
from collections import Counter
import json
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter
from scipy.signal import correlate

# Pixel seeds are hand-picked on the neutral, zero-offset reference. Coordinates
# in BOARD_MM are from PCB-0004 REV00 (KiCad), in image order with Y downward.
MARKS = ("FID1", "FID2", "FID3", "FID4", "FID5")
BOARD_MM = np.array([[0, 0], [-10, -5], [10, -5], [-10, 10], [10, 10]])
REFERENCE_PX = np.array([[1840, 1080], [1460, 889], [2220, 890],
                         [1460, 1462], [2220, 1464]])
CROP_PX = 1024
INPUT_PX = 448
HEATMAP_PX = INPUT_PX // 2
VALIDATION_POSITIONS = {5, 10, 15, 20, 25}


def read_jsonl(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def read_capture(folder):
    session = json.loads((folder / "session.json").read_text())
    rows = read_jsonl(folder / "frames.jsonl")
    names = {row["image"] for row in rows}
    if (session["status"] != "complete"
            or len(names) != len(rows) or len(rows) != session["frames_written"]
            or any(Path(name).name != name or not (folder / name).is_file() for name in names)):
        raise ValueError(f"Incomplete or inconsistent capture: {folder}")
    return rows


def feature(image, xy, radius):
    x, y = np.rint(xy).astype(int)
    patch = np.asarray(image.crop((x-radius, y-radius, x+radius+1, y+radius+1))
                       .convert("L"), dtype=np.float32)
    return gaussian_filter(patch, 1) - gaussian_filter(patch, 4)


def match(image, expected, template, search=25):
    template = template - template.mean()
    radius = len(template) // 2
    patch = feature(image, expected, radius + search)
    kernel = np.ones_like(template)
    area = template.size
    total = correlate(patch, kernel, mode="valid")
    variance = correlate(patch**2, kernel, mode="valid") - total**2 / area
    response = correlate(patch, template, mode="valid")
    response /= np.sqrt(np.maximum(variance, 1e-6) * np.sum(template**2))
    peak = np.array(np.unravel_index(response.argmax(), response.shape))
    return np.rint(expected) + peak[::-1] - search, float(response[tuple(peak)])


def affine(points):
    design = np.column_stack((BOARD_MM, np.ones(len(MARKS))))
    transform = np.linalg.lstsq(design[1:], np.asarray(points)[1:], rcond=None)[0]
    return transform, design @ transform


def prepare(positive, covered, output):
    output.mkdir(parents=True, exist_ok=True)
    records = []
    for folder, center_visible in ((positive, True), (covered, False)):
        frames = read_capture(folder)
        reference, = [r for r in frames if r["lighting_profile"] == "neutral"
                      and r["offset_mm"] == [0, 0] and r["frame"] == 1]
        with Image.open(folder / reference["image"]) as image:
            templates = [feature(image, xy, radius)
                         for xy, radius in zip(REFERENCE_PX, (28, 62, 62, 62, 62))]
        for row in frames:
            estimate = REFERENCE_PX + (np.array(row["projected_center_px"])
                                       - reference["projected_center_px"])
            source = folder / row["image"]
            with Image.open(source) as image:
                matches = [match(image, xy, template) if i or center_visible else (xy, 0)
                           for i, (xy, template) in enumerate(zip(estimate, templates))]
                points, scores = map(np.array, zip(*matches))
                transform, reprojection = affine(points)
                corner_error = np.linalg.norm(points[1:] - reprojection[1:], axis=1).max()
                center_error = np.linalg.norm(points[0] - reprojection[0])
                basis = transform[:2]
                scales = np.linalg.norm(basis, axis=1)
                # Reflections weaken intensity matching at off-axis waypoints. Also
                # require plausible scale, orientation, and perpendicular axes.
                corners_ok = (
                    corner_error <= 3 and min(scores[1:]) >= .28
                    and np.all((35 < scales) & (scales < 41))
                    and np.max(np.abs(basis[[0, 1], [1, 0]])) < 2
                    and np.min(np.diag(basis)) > 0
                )
                center_ok = scores[0] >= .55 and center_error <= 5 and (corners_ok or (
                    corner_error <= 3 and min(scores[1:]) >= .20
                    and np.all((35 < scales) & (scales < 41))
                ))
                states = ([1 if center_ok else -1] if center_visible else [0])
                states += [1 if corners_ok else -1] * 4
                origin = np.rint(estimate[0]).astype(int)
                origin -= CROP_PX // 2
                if np.any(origin < 0) or np.any(origin + CROP_PX > image.size):
                    raise ValueError(f"Datum crop leaves image: {source}")
                target = Path(folder.name) / source.name
                path = output / target
                path.parent.mkdir(exist_ok=True)
                preview = image.crop((*origin, *(origin + CROP_PX))).convert("RGB")
                preview.resize((INPUT_PX, INPUT_PX), Image.Resampling.LANCZOS).save(path)
                records.append({
                    "session": folder.name, "position": row["position_index"],
                    "light": row["lighting_profile"], "repeat": row["frame"],
                    "crop": target.as_posix(), "source": str(source),
                    "crop_origin_px": origin.tolist(), "landmarks": dict(zip(MARKS, states)),
                    "xy_input_px": (((points - origin) + .5) * INPUT_PX / CROP_PX - .5).tolist(),
                    "correlation": scores.tolist(), "corner_fit_px": float(corner_error),
                    "center_check_px": float(center_error) if center_visible else None,
                    "split": "validation" if row["position_index"] in VALIDATION_POSITIONS else "train",
                })
    manifest = output / "labels.jsonl"
    manifest.write_text("".join(json.dumps(row) + "\n" for row in records))
    make_review(output, records)
    for split in ("train", "validation"):
        print(split, Counter((r["light"], r["landmarks"]["FID1"]) for r in records
                             if r["split"] == split))
    print(manifest)


def add_history(manifest, positive, covered):
    """Reuse the prior approved training split. Historical corner labels are unknown."""
    records = read_jsonl(manifest)
    if any(row.get("cohort") == "historical" for row in records):
        raise ValueError("Start from the RGB-only manifest")
    output = manifest.parent
    for folder, center_visible in ((positive, True), (covered, False)):
        frames = read_capture(folder)
        labels = folder / "analysis" / "labels.jsonl"
        coordinates = ({row["image"]: row["candidate_center_px"] for row in read_jsonl(labels)
                        if row["label_status"] in {"candidate", "confirmed"}}
                       if center_visible else {})
        for row in frames:
            if center_visible and row["image"] not in coordinates:
                continue
            center = np.asarray(row["projected_center_px"])
            if center.shape != (2,) or not np.isfinite(center).all():
                raise ValueError(f"Invalid historical projection in {row['image']}")
            origin = np.rint(center).astype(int) - CROP_PX // 2
            point = np.asarray(coordinates.get(row["image"], center))
            if center_visible and (not np.isfinite(point).all()
                                   or np.any(point < 0) or np.any(point >= row["image_size_px"])):
                raise ValueError(f"Invalid historical center in {row['image']}")
            source = folder / row["image"]
            target = Path("historical") / folder.name / source.name
            path = output / target
            path.parent.mkdir(parents=True, exist_ok=True)
            with Image.open(source) as image:
                if image.size != tuple(row["image_size_px"]):
                    raise ValueError(f"Unexpected image size in {source}")
                # Edge positions use the same zero-padding behavior as PIL crop.
                image.crop((*origin, *(origin + CROP_PX))).convert("RGB").resize(
                    (INPUT_PX, INPUT_PX), Image.Resampling.LANCZOS).save(path)
            xy = (((point - origin) + .5) * INPUT_PX / CROP_PX - .5).tolist()
            records.append({
                "cohort": "historical", "session": folder.name, "light": "historical",
                "crop": target.as_posix(), "source": str(source), "crop_origin_px": origin.tolist(),
                "source_size_px": row["image_size_px"],
                "landmarks": dict(zip(MARKS, [int(center_visible), -1, -1, -1, -1])),
                "xy_input_px": [xy, [0, 0], [0, 0], [0, 0], [0, 0]], "split": "train",
            })
    combined = output / "labels-combined.jsonl"
    combined.write_text("".join(json.dumps(row) + "\n" for row in records))
    print(Counter((row.get("cohort", "rgb"), row["split"], row["landmarks"]["FID1"])
                  for row in records))
    print(combined)


def label_historical_corners(manifest):
    rows = read_jsonl(manifest)
    reference, = [row for row in rows if row.get("position") == 1
                  and row["light"] == "neutral" and row["repeat"] == 1
                  and row["landmarks"]["FID1"] == 1]
    expected = np.asarray(reference["xy_input_px"])[1:]
    radius, search = 26, 12
    with Image.open(manifest.parent / reference["crop"]) as image:
        templates = [feature(image, xy, radius) for xy in expected]
    accepted = Counter()
    for row in rows:
        if row.get("cohort") != "historical":
            continue
        path = manifest.parent / row["crop"]
        origin = np.asarray(row["crop_origin_px"])
        expected_source = origin + (expected + .5) * CROP_PX / INPUT_PX - .5
        margin = (radius + search) * CROP_PX / INPUT_PX
        with Image.open(row["source"]) as original:
            source_size = original.size
        if np.any(expected_source < margin) or np.any(expected_source + margin >= source_size):
            accepted["out_of_frame"] += 1
            continue
        with Image.open(path) as image:
            matches = [match(image, xy, template, search) for xy, template in zip(expected, templates)]
        points, quality = map(np.array, zip(*matches))
        original_px = points * CROP_PX / INPUT_PX
        transform, projected = affine(np.vstack(([0, 0], original_px)))
        scales = np.linalg.norm(transform[:2], axis=1)
        error = np.linalg.norm(original_px - projected[1:], axis=1).max()
        center_check = np.linalg.norm(
            projected[0] - np.asarray(row["xy_input_px"][0]) * CROP_PX / INPUT_PX)
        if (min(quality) >= .31 and error <= 3.5 and np.all((35 < scales) & (scales < 41))
                and np.max(np.abs(transform[:2][[0, 1], [1, 0]])) < 2
                and np.min(np.diag(transform[:2])) > 0
                and (row["landmarks"]["FID1"] == 0 or center_check <= 7)):
            for mark, xy, score in zip(MARKS[1:], points, quality):
                row["landmarks"][mark] = 1
                row["xy_input_px"][MARKS.index(mark)] = xy.tolist()
                row.setdefault("corner_correlation", {})[mark] = float(score)
            accepted["historical_with_corners"] += 1
        else:
            accepted["uncertain_corners"] += 1
    output = manifest.parent / "labels-training.jsonl"
    output.write_text("".join(json.dumps(row) + "\n" for row in rows))
    print(accepted)
    print(output)


def make_review(output, records):
    """Show held-out waypoints and all rejected first repeats for visual review."""
    rows = [r for r in records if r["repeat"] == 1
            and (r["split"] == "validation" or -1 in r["landmarks"].values())]
    size = 180
    sheet = Image.new("RGB", (6 * size, ((len(rows)+5)//6) * (size+25)), "#191919")
    caption = ImageDraw.Draw(sheet)
    for index, row in enumerate(rows):
        with Image.open(output / row["crop"]) as image:
            thumb = image.resize((size, size))
        draw = ImageDraw.Draw(thumb)
        for mark, xy in zip(MARKS, row["xy_input_px"]):
            state = row["landmarks"][mark]
            if state == 0:
                continue
            x, y = np.array(xy) * size / INPUT_PX
            color = "lime" if state == 1 else "red"
            draw.ellipse((x-3, y-3, x+3, y+3), outline=color)
            draw.text((x+4, y-5), mark, fill=color)
        x, y = index % 6 * size, index // 6 * (size + 25)
        sheet.paste(thumb, (x, y))
        caption.text((x+3, y+size+3),
                     f'{row["session"][-6:]}  {row["position"]:02}  {row["light"]}', fill="white")
    sheet.save(output / "label-review.jpg", quality=90)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    labels = commands.add_parser("prepare")
    labels.add_argument("--visible", type=Path, required=True)
    labels.add_argument("--covered", type=Path, required=True)
    labels.add_argument("--output", type=Path, required=True)
    history = commands.add_parser("add-history")
    history.add_argument("--labels", type=Path, required=True)
    history.add_argument("--visible", type=Path, required=True)
    history.add_argument("--covered", type=Path, required=True)
    geometry = commands.add_parser("history-geometry")
    geometry.add_argument("--labels", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.visible.resolve(), args.covered.resolve(), args.output.resolve())
    elif args.command == "add-history":
        add_history(args.labels.resolve(), args.visible.resolve(), args.covered.resolve())
    else:
        label_historical_corners(args.labels.resolve())


if __name__ == "__main__":
    main()
