"""Replay a Datum PCB ONNX export on recorded images, without operating OpenPnP."""
import argparse
from collections import Counter
import json
from pathlib import Path
import sys

import numpy as np
import onnxruntime as ort
from PIL import Image

from datum_decode import SOURCE_PER_INPUT, decode, geometry, refine_homing
from datum_training import CROP_PX, INPUT_PX, MARKS, affine, read_jsonl


def inference(session, image):
    image = image.convert("RGB").resize((INPUT_PX, INPUT_PX), Image.Resampling.LANCZOS)
    tensor = np.asarray(image, dtype=np.float32).transpose(2, 0, 1)[None] / 255
    return decode(session.run(None, {"image": tensor})[0][0])


def p95(values):
    return round(float(np.percentile(values, 95)), 3) if len(values) else None


def rgb_report(session, manifest, split="validation"):
    errors = {name: [] for name in MARKS}
    counts = Counter()
    scale_errors, angle_errors, center_errors, edge_errors = [], [], [], []
    for row in read_jsonl(manifest):
        if split != "all" and row["split"] != split:
            continue
        with Image.open(manifest.parent / row["crop"]) as image:
            points, _, accepted = inference(session, image)
        labels = row["landmarks"]
        expected = np.asarray(row["xy_input_px"])
        for index, name in enumerate(MARKS):
            if labels[name] == 1:
                counts[name + "_visible"] += 1
                counts[name + "_accepted"] += int(accepted[index])
                if accepted[index]:
                    error = np.linalg.norm(points[index] - expected[index]) * SOURCE_PER_INPUT
                    errors[name].append(error)
                    if index == 0:
                        origin = np.asarray(row["crop_origin_px"])
                        estimate = origin + (points[0] + .5) * SOURCE_PER_INPUT - .5
                        target = origin + (expected[0] + .5) * SOURCE_PER_INPUT - .5
                        with Image.open(row["source"]) as original:
                            refined = refine_homing(original, estimate)
                        edge_errors.append(np.linalg.norm(refined - target))
        if labels["FID1"] == 0:
            counts["covered"] += 1
            counts["false_homing"] += int(accepted[0])
        if all(labels[name] == 1 for name in MARKS[1:]):
            counts["geometry_available"] += 1
            fit = geometry(points, accepted)
            if fit is None:
                continue
            counts["geometry_accepted"] += 1
            transform, projected = fit
            reference, _ = affine(expected * SOURCE_PER_INPUT)
            scale = np.linalg.norm(transform[:2], axis=1)
            ref_scale = np.linalg.norm(reference[:2], axis=1)
            scale_errors.append(np.abs(scale / ref_scale - 1) * 100)
            angle = np.arctan2(transform[0, 1], transform[0, 0])
            ref_angle = np.arctan2(reference[0, 1], reference[0, 0])
            angle_errors.append(abs(np.rad2deg((angle - ref_angle + np.pi) % (2 * np.pi) - np.pi)))
            if labels["FID1"] == 1:
                center_errors.append(np.linalg.norm(projected[0] - expected[0] * SOURCE_PER_INPUT))
    return dict(counts) | {
        "p95_source_px": {name: p95(values) for name, values in errors.items()},
        "fid1_edge_refined_p95_source_px": p95(edge_errors),
        "geometry_scale_error_p95_percent_xy": (np.percentile(scale_errors, 95, axis=0).tolist()
                                                if scale_errors else None),
        "geometry_rotation_error_p95_deg": p95(angle_errors),
        "geometry_center_error_p95_source_px": p95(center_errors),
    }


def archive_report(session, project):
    """Use the original homing benchmark's held-back images and reference labels."""
    sys.path.insert(0, str(project))
    from label_fiducial_sweep import label_image

    data = project / "data"
    benchmark = data / "models/fiducial-supervisor-comparison/test-results.jsonl"
    archive = data / "fiducial"
    cases = {"visible", "covered", "hard_negative"}
    reference_runs = [row for row in read_jsonl(benchmark)
                      if row["run"] == "qwen-large" and row["test"] in cases]
    captures = {name: {row["image"]: row for row in read_jsonl(archive / name / "frames.jsonl")}
                for name in {row["capture"] for row in reference_runs}}
    results = {case: Counter(total=0, accepted=0, previous_accepted=0) for case in sorted(cases)}
    errors, edge_errors, previous_errors = [], [], []
    for test in reference_runs:
        kind, capture, name = (test[key] for key in ("test", "capture", "image"))
        source = archive / capture
        frame = captures[capture][name]
        center = np.asarray(test["crop_center"])
        origin = center - CROP_PX // 2
        needs_reference = kind == "visible" and test["error_px"] is not None
        with Image.open(source / name) as image:
            points, _, accepted = inference(
                session, image.crop((*origin, *(origin + CROP_PX))))
            if needs_reference and accepted[0]:
                prediction = origin + (points[0] + .5) * SOURCE_PER_INPUT - .5
                refined = refine_homing(image, prediction)
        prior = test["visibility"] >= 0 and test["heatmap_peak"] >= 0
        counts = results[kind]
        counts["total"] += 1
        counts["accepted"] += int(accepted[0])
        counts["previous_accepted"] += int(prior)
        if needs_reference and accepted[0]:
            measured = label_image(source, frame, review_dir=None)["candidate_center_px"]
            errors.append(np.linalg.norm(prediction - measured))
            edge_errors.append(np.linalg.norm(refined - measured))
        if needs_reference and prior:
            previous_errors.append(test["error_px"])
    return {"cases": results, "p95_source_px": p95(errors), "previous_p95_source_px": p95(previous_errors), "edge_refined_p95_source_px": p95(edge_errors),
            "hard_negative_note": "Archive locations came from the previous smaller input crop. The "
                                  "windowed decoder still limits accepted distance about the test location."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--labels", type=Path, required=True)
    parser.add_argument("--split", choices=("validation", "all"), default="validation")
    parser.add_argument("--archive-project", type=Path, help="Local lumen-vision project")
    args = parser.parse_args()
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    session = ort.InferenceSession(str(args.model), options, providers=["CPUExecutionProvider"])
    print(json.dumps({"model": str(args.model), "rgb": rgb_report(session, args.labels, args.split)}), flush=True)
    if args.archive_project:
        print(json.dumps({"archive": archive_report(session, args.archive_project)}), flush=True)


if __name__ == "__main__":
    main()
