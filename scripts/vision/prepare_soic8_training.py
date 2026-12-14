#!/usr/bin/env python3
"""Build a grouped SOIC-8 presence dataset and audit it using local Magnitude."""

import argparse
import base64
from collections import Counter, defaultdict
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib import request

from PIL import Image, ImageEnhance, ImageOps

MAGNITUDE_URL = "http://127.0.0.1:10100/inference/v1"
PROMPT = (
    "This is a view from an upward-looking pick-and-place camera. Ignore the circular nozzle, "
    "illumination ring and reflections. Is a rectangular electronic part held over the lens? "
    "A part can show either its printed top or a bright rectangle in the middle of its underside. "
    "Return only JSON: {\"state\": \"held\" | \"empty\" | \"unclear\", "
    "\"exposed_pad\": true | false | null}. An empty nozzle or empty scene is empty. "
    "Set exposed_pad to true only for the rectangular metal pad on a held part, never for a nozzle."
)
NEGATIVE_HOLDOUT = {"N08": "validation", "N045": "test", "N75": "test"}


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def read_rows(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8-sig").splitlines() if line.strip()]


def load_groups(photos):
    groups = {}
    seen = set()
    for frames in sorted(photos.glob("**/frames.jsonl")):
        folder = frames.parent
        source = read_json(folder / "session.json")
        if source.get("status") != "completed" or source.get("label_source") != "operator":
            continue
        key = folder.relative_to(photos).as_posix()
        rows = read_rows(frames)
        if len(rows) != source["frames_written"]:
            raise ValueError(f"Frame count mismatch: {key}")
        group = []
        for frame in rows:
            state = frame["state"]
            present = frame["part_present"]
            if present != (state == "held_part") or state not in {"held_part", "empty_tip", "bare_nozzle"}:
                raise ValueError(f"Inconsistent label: {key}/{frame['image']}")
            variant = frame.get("part_variant")
            ring_sweep = key.startswith("bottom-ring-light-")
            if ring_sweep and present:
                # These ordinary SOIC-8 specimens may recur in the later, held-out acquisition.
                continue
            if present and (variant not in {"SOIC-8", "SOIC-8-EP"} or not frame.get("specimen_id")):
                raise ValueError(f"Missing SOIC-8 specimen identity: {key}/{frame['image']}")
            tip = (frame.get("tip_label") or "").split(" ")[0]
            if present:
                split = ("validation" if variant == "SOIC-8-EP" else "test") if frame["nozzle_name"] == "N2" else "train"
                specimen = frame["specimen_id"]
                seen.add((variant, frame["nozzle_name"], specimen))
            else:
                split = "test" if ring_sweep and frame["nozzle_name"] == "N2" else NEGATIVE_HOLDOUT.get(tip, "train")
                specimen = None
            photo = folder / frame["image"]
            if not photo.is_file():
                raise ValueError(f"Original is missing: {photo}")
            group.append({"photo": photo, "source": f"{key}/{frame['image']}", "group": key, "split": split,
                          "specimen": specimen, "present": present, "variant": variant,
                          "tip": tip, "nozzle": frame.get("nozzle_name"), "stage": frame.get("stage"),
                          "offsets": frame.get("offsets_mm"), "size": frame["size_px"]})
        if group:
            groups[key] = group
    if len(seen) != 4:
        raise ValueError(f"Expected two picks for each SOIC-8 variant, found {len(seen)} specimen groups")
    if len({r["tip"] for group in groups.values() for r in group if not r["present"]}) < 6:
        raise ValueError("The historic multi-tip negative archive is incomplete")
    return groups


def square_image(row, fraction):
    with Image.open(row["photo"]) as original:
        width, height = original.size
        if [width, height] != row["size"]:
            raise ValueError(f"Frame size mismatch: {row['source']}")
        side = round(min(width, height) * fraction)
        x, y = (width - side) // 2, (height - side) // 2
        crop = original.crop((x, y, x + side, y + side)).convert("RGB")
    return crop.resize((384, 384), Image.Resampling.BILINEAR)


def magnitude(path, model, image):
    encoded = BytesIO()
    image.save(encoded, format="JPEG", quality=92)
    url = "data:image/jpeg;base64," + base64.b64encode(encoded.getvalue()).decode()
    payload = {"model": model, "max_tokens": 140, "temperature": 0,
               "chat_template_kwargs": {"enable_thinking": False},
               "messages": [{"role": "user", "content": [{"type": "text", "text": PROMPT},
                           {"type": "image_url", "image_url": {"url": url}}]}]}
    query = request.Request(MAGNITUDE_URL + "/chat/completions", json.dumps(payload).encode(),
                            {"Content-Type": "application/json"})
    with request.urlopen(query, timeout=100) as response:
        message = json.load(response)["choices"][0]["message"]
    content = message.get("content") or ""
    try:
        cleaned = content.strip().removeprefix("```json").removeprefix("```").removesuffix("```").strip()
        decision = json.loads(cleaned)
        if decision["state"] not in ("held", "empty", "unclear") or decision["exposed_pad"] not in (True, False, None):
            raise ValueError("Invalid classification")
    except (ValueError, KeyError, TypeError):
        decision = {"state": "unclear", "exposed_pad": None}
    return {"source": path, "model": model, "response": content, **decision}


def audit(groups, pilot, model):
    output = pilot / "magnitude-feedback.jsonl"
    previous = {row["source"]: row for row in read_rows(output)} if output.exists() else {}
    for group in groups.values():
        strata = defaultdict(list)
        for row in group:
            strata[row["nozzle"]].append(row)
        for rows in strata.values():
            if rows[0]["present"]:
                rotating = [row for row in rows if row["stage"] == "rotation"]
                subset = [rows[len(rows) // 3], rotating[0], rotating[-1]]
            else:
                subset = [rows[len(rows) // 2]]
            for row in subset:
                source = row["source"]
                if (source in previous and previous[source]["model"] == model
                        and previous[source]["split"] == row["split"]):
                    continue
                reply = magnitude(source, model, square_image(row, .70))
                expected = "held" if row["present"] else "empty"
                reply.update(expected=expected, split=row["split"], variant=row["variant"], tip=row["tip"],
                             label_agrees=reply["state"] == expected)
                with output.open("a", encoding="utf-8") as stream:
                    stream.write(json.dumps(reply) + "\n")
                previous[source] = reply
                print(f"Magnitude {reply['state']} / {expected}: {source}", flush=True)
    return {source: row for source, row in previous.items() if row["model"] == model}


def transformed(image, index):
    # Apply the same deterministic augmentation schedule to parts and empty tips.
    if index % 4 == 0:
        return ImageOps.grayscale(image).convert("RGB")
    if index % 4 == 1:
        return ImageEnhance.Brightness(image).enhance(.66)
    if index % 4 == 2:
        return ImageEnhance.Brightness(image).enhance(1.33)
    return ImageEnhance.Color(image).enhance(.35)


def prepare(groups, feedback, output):
    images = output / "images"
    images.mkdir(parents=True)
    labels = []
    splits = {}
    counts = defaultdict(Counter)
    skipped = []
    trainers = sorted((row for group in groups.values() for row in group if row["split"] == "train"),
                      key=lambda row: sha256(row["source"].encode()).hexdigest())
    augment = {row["source"]: i for i, row in enumerate(trainers[::2])}
    for group in groups.values():
        for row in group:
            proposal = feedback.get(row["source"])
            if (row["split"] == "train" and proposal is not None
                    and proposal["state"] != "unclear" and not proposal["label_agrees"]):
                skipped.append(row["source"])
                continue
            base = square_image(row, .85)
            views = [base]
            if row["source"] in augment:
                views.append(transformed(base, augment[row["source"]]))
            label = "present" if row["present"] else "absent"
            splits[row["group"]] = row["split"]
            for index, view in enumerate(views):
                encoded = BytesIO()
                view.save(encoded, format="JPEG", quality=94)
                data = encoded.getvalue()
                key = sha256(row["source"].encode()).hexdigest()[:20]
                image = f"images/{key}-{index}.jpg"
                (output / image).write_bytes(data)
                labels.append({"image": image, "source_image": row["source"], "size_px": [384, 384],
                               "sha256": sha256(data).hexdigest(), "session_id": row["group"],
                               "specimen_id": row["specimen"], "status": "reviewed",
                               "reviewer": "operator metadata with sampled Magnitude audit",
                               "label": {"part_presence": label, "pose": None}})
                counts[row["split"]][label] += 1
    (output / "labels.jsonl").write_text("".join(json.dumps(item) + "\n" for item in labels))
    (output / "splits.json").write_text(json.dumps(splits, indent=2) + "\n")
    summary = {"counts": counts, "magnitude_audited": len(feedback),
               "audit_disagreements": [p for p in feedback.values() if not p["label_agrees"]],
               "excluded_training_disagreements": skipped,
               "preprocessing": "center square 85% of shorter edge, 384px"}
    (output / "preparation.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({key: value for key, value in summary.items() if key != "audit_disagreements"}, indent=2))


def review_predictions(groups, predictions, model):
    rows = {row["source"]: row for group in groups.values() for row in group}
    ranked = defaultdict(list)
    for prediction in read_rows(predictions):
        source = prediction["source_image"]
        if source in rows and prediction["image"].endswith("-0.jpg"):
            ranked[prediction["split"]].append(prediction)
    output = predictions.with_name("magnitude-training-feedback.jsonl")
    with output.open("x", encoding="utf-8") as stream:
        for split, candidates in ranked.items():
            # A negative signed margin means a wrong decision, followed by weaker correct decisions.
            weakest = sorted(candidates, key=lambda p: p["score"] if p["present"] else -p["score"])[:4]
            for prediction in weakest:
                row = rows[prediction["source_image"]]
                review = magnitude(row["source"], model, square_image(row, .70))
                stream.write(json.dumps({**prediction, **review}) + "\n")
                stream.flush()
                print(f"Magnitude feedback {split}: {review['state']} on {row['source']}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pilot", type=Path, required=True)
    parser.add_argument("--model")
    parser.add_argument("--review-predictions", type=Path)
    args = parser.parse_args()
    output = args.pilot / "prepared"
    if output.exists() and not args.review_predictions:
        parser.error("Prepared data already exists")
    groups = load_groups(args.pilot / "photos")
    with request.urlopen(MAGNITUDE_URL + "/models", timeout=10) as response:
        available = [entry["id"] for entry in json.load(response)["data"]]
    model = args.model or (available[0] if len(available) == 1 else None)
    if model not in available:
        parser.error("Select the running Magnitude model with --model")
    if args.review_predictions:
        review_predictions(groups, args.review_predictions, model)
        return
    feedback = audit(groups, args.pilot, model)
    with TemporaryDirectory(prefix=".prepare-", dir=args.pilot) as temporary:
        staged = Path(temporary) / "prepared"
        prepare(groups, feedback, staged)
        staged.rename(output)


if __name__ == "__main__":
    main()
