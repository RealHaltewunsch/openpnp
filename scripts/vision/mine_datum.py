"""Find weak Datum PCB detections in the training split and have Inkling audit the labels."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

import numpy as np
import onnxruntime as ort
from PIL import Image

from datum_decode import HOMING_RADIUS_SOURCE_PX, SOURCE_PER_INPUT, decode, geometry
from datum_training import CROP_PX, HEATMAP_PX, INPUT_PX, MARKS, read_jsonl
from supervise_datum import MODEL, PROMPT, SAMPLING, api_key, ask, panel

POSITIVE_MARGIN_LOGIT = 1.5
COVERED_MARGIN_LOGIT = 2.5
OFFSETS_PX = ((68, 0), (0, 68), (-68, 0), (0, -68),
              (48, 48), (-48, 48), (-48, -48), (48, -48))
CONFIRMED_WEIGHT = 3.0


def issues_for(logits, row):
    points, scores, accepted = decode(logits)
    expected = np.asarray(row["xy_input_px"])
    states = row["landmarks"]
    error = np.linalg.norm(points - expected, axis=1) * SOURCE_PER_INPUT
    issues = {}
    for index, name in enumerate(MARKS):
        state = states[name]
        if state == 0:
            if accepted[index]:
                issues[name] = (5, "false_acceptance")
            elif scores[index] >= -COVERED_MARGIN_LOGIT:
                issues[name] = (2, "weak_rejection")
        elif state == 1:
            if not accepted[index] or error[index] > (5 if index == 0 else 10):
                issues[name] = (4, "miss_or_position_error")
            elif index:
                y, x = np.unravel_index(logits[index].argmax(), (HEATMAP_PX, HEATMAP_PX))
                if np.linalg.norm(2 * np.array([x, y]) - points[index]) * SOURCE_PER_INPUT > 15:
                    issues[name] = (2, "competing_peak")
            elif scores[index] < POSITIVE_MARGIN_LOGIT:
                issues[name] = (2, "weak_acceptance")
    if all(states[name] == 1 for name in MARKS[1:]) and geometry(points, accepted) is None:
        for name in MARKS[1:]:
            issues.setdefault(name, (3, "invalid_geometry"))
    return issues


def shifted_row(row, offset, image):
    origin = np.asarray(row["crop_origin_px"]) + offset
    points = np.asarray(row["xy_input_px"]) - np.asarray(offset) / SOURCE_PER_INPUT
    if np.any(origin < 0) or np.any(origin + CROP_PX > image.size):
        return None
    if row["landmarks"]["FID1"] >= 0:
        center_distance = np.linalg.norm((points[0] + .5 - INPUT_PX / 2) * SOURCE_PER_INPUT)
        if center_distance > HOMING_RADIUS_SOURCE_PX - 5:
            return None
    if any(row["landmarks"][mark] == 1 and np.any((point < 0) | (point >= INPUT_PX))
           for mark, point in zip(MARKS, points)):
        return None
    return {**row, "crop_origin_px": origin.tolist(), "xy_input_px": points.tolist(),
            "feedback_offset_px": list(offset)}


def model_issues(session, image, row):
    values = np.asarray(image.convert("RGB"), dtype=np.float32).transpose(2, 0, 1)[None] / 255
    logits = session.run(None, {"image": values})[0][0]
    if not np.isfinite(logits).all():
        raise ValueError(f"Nonfinite heatmap in {row['crop']}")
    return issues_for(logits, row), float(decode(logits)[1][0])


def rendered_shift(original, row):
    x, y = row["crop_origin_px"]
    return original.crop((x, y, x + CROP_PX, y + CROP_PX)).convert("RGB").resize(
        (INPUT_PX, INPUT_PX), Image.Resampling.LANCZOS)


def store_shift(folder, row):
    token = hashlib.sha256(json.dumps([row["source"], row["crop_origin_px"]]).encode()).hexdigest()[:24]
    target = Path("feedback-crops") / (token + ".png")
    path = folder / target
    path.parent.mkdir(exist_ok=True)
    with Image.open(row["source"]) as original:
        rendered_shift(original, row).save(path)
    return {**row, "crop": target.as_posix()}


def apply_review(row, issues, verdicts):
    labels = row["landmarks"].copy()
    weights, unresolved = {}, []
    for mark in issues:
        if verdicts.get(mark) == {0: "covered", 1: "centered"}[labels[mark]]:
            weights[mark] = CONFIRMED_WEIGHT
        else:
            labels[mark] = -1
            unresolved.append(mark)
    return {**row, "landmarks": labels, "training_weights": weights,
            "feedback_unresolved": unresolved}


def write_jsonl(path, rows):
    temporary = path.with_suffix(".tmp")
    with temporary.open("w", encoding="utf-8") as file:
        for row in rows:
            file.write(json.dumps(row) + "\n")
    temporary.replace(path)


def mine(labels, model, limit, pilot):
    labels = labels.resolve()
    rows = read_jsonl(labels)
    if not rows or any("training_weights" in row for row in rows):
        raise ValueError("Provide the original Inkling-reviewed training manifest")
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    session = ort.InferenceSession(str(model), options, providers=["CPUExecutionProvider"])
    candidates = []
    weakest = {0: [], 1: []}
    train_indices = [i for i, row in enumerate(rows) if row["split"] == "train"]
    if pilot:
        # Keep a sample of each capture cohort, not just the first (RGB) rows.
        train_indices = train_indices[::max(1, len(train_indices) // 64)]
    for count, index in enumerate(train_indices, 1):
        row = rows[index]
        if max(row["landmarks"].values()) < 0:
            continue
        with Image.open(labels.parent / row["crop"]) as image:
            issues, _ = model_issues(session, image, row)
        if issues:
            severity = max(priority for priority, _ in issues.values())
            candidates.append((-severity, index, False, issues, row))
        with Image.open(row["source"]) as original:
            shifted = shifted_row(row, OFFSETS_PX[index % len(OFFSETS_PX)], original)
            if shifted is not None:
                shifted_issues, shifted_score = model_issues(session, rendered_shift(original, shifted), shifted)
                if shifted_issues:
                    severity = max(priority for priority, _ in shifted_issues.values())
                    candidates.append((-severity, index, True, shifted_issues, shifted))
                state = row["landmarks"]["FID1"]
                if not shifted_issues and state in weakest:
                    margin = shifted_score if state == 1 else -shifted_score
                    weakest[state].append((margin, index, True, {"FID1": (1, "low_relative_margin")}, shifted))
        if count % 250 == 0:
            print(f"Detector {count}/{len(train_indices)}", flush=True)

    assessed = sorted(candidates)[:limit]
    if len(assessed) < limit:
        # A good baseline may have few actual errors. Fill the review budget with
        # its least confident displaced examples, balanced over FID1 states.
        remaining = limit - len(assessed)
        visible, covered = sorted(weakest[1]), sorted(weakest[0])
        counts = (min(len(visible), (remaining + 1) // 2), min(len(covered), remaining // 2))
        assessed += visible[:counts[0]] + covered[:counts[1]]
    stem = "labels-training-feedback" + ("-pilot" if pilot else "")
    prefix = labels.with_name(stem)
    report = prefix.with_name(stem + "-review.jsonl")
    cache = {item["key"]: item["verdicts"] for item in read_jsonl(report)
             if item["status"] == "reviewed"} if report.exists() else {}
    key = api_key() if assessed else None
    stats = Counter()
    extra = []
    print(f"{len(candidates)} flagged cases; reviewing {len(assessed)} including weak margins", flush=True)
    with report.open("a", encoding="utf-8", buffering=1) as journal:
        for count, (_, index, shifted, issues, row) in enumerate(assessed, 1):
            marks = [name for name in MARKS if name in issues]
            view = panel(row, marks)
            fingerprint = hashlib.sha256(
                json.dumps([MODEL, SAMPLING, PROMPT, row["source"], marks]).encode() + view
            ).hexdigest()
            verdicts = cache.get(fingerprint)
            new_review = verdicts is None
            if new_review:
                verdicts, status = ask(view, marks, MODEL, key)
            updated = apply_review(row, issues, verdicts)
            stats["weighted_marks"] += len(updated["training_weights"])
            stats["unresolved_marks"] += len(updated["feedback_unresolved"])
            updated["feedback_issues"] = {name: reason for name, (_, reason) in issues.items()}
            if new_review:
                entry = {"key": fingerprint, "source": row["source"], "status": status,
                         "offset_px": row.get("feedback_offset_px", [0, 0]),
                         "expected": {mark: row["landmarks"][mark] for mark in marks},
                         "issues": updated["feedback_issues"], "verdicts": verdicts,
                         "unresolved": updated["feedback_unresolved"]}
                journal.write(json.dumps(entry) + "\n")
                if status == "reviewed":
                    cache[fingerprint] = verdicts
            if shifted:
                if updated["training_weights"]:
                    extra.append(store_shift(labels.parent, updated))
            else:
                rows[index] = updated
            print(f"Inkling {count}/{len(assessed)} {dict(stats)}", flush=True)
    if not assessed or not stats["weighted_marks"]:
        raise ValueError("No independently confirmed weak training marks. Review the report before retraining.")
    output = prefix.with_suffix(".jsonl")
    write_jsonl(output, rows + extra)
    print(f"Labels: {output}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--labels", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--max-review", type=int, default=120)
    parser.add_argument("--pilot", action="store_true")
    args = parser.parse_args()
    if args.max_review < 1:
        parser.error("--max-review must be positive")
    mine(args.labels, args.model, args.max_review, args.pilot)


if __name__ == "__main__":
    main()
