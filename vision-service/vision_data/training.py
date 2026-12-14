"""Fit an offline presence head from reviewed labels and a frozen ONNX encoder."""

from collections import Counter
import json
from pathlib import Path
import tempfile

from PIL import Image

from .__main__ import indexed, jsonl, read_image, validate_label

SPLITS = ("train", "validation", "test")
CLASSES = ("absent", "present")


def prepare(rows, session_splits):
    if not isinstance(session_splits, dict) or set(session_splits.values()) - set(SPLITS):
        raise ValueError("Splits must map session IDs to train, validation or test")
    groups = {name: [] for name in SPLITS}
    owners = {}
    counts = {name: Counter() for name in SPLITS}
    for key, row in indexed(rows).items():
        if row.get("status") != "reviewed" or not row.get("reviewer"):
            raise ValueError(f"Unreviewed label in training input: {key}")
        presence = validate_label(row["label"], row["size_px"])["part_presence"]
        if presence == "unclear":
            continue
        session = row["session_id"]
        split = session_splits.get(session)
        if split is None:
            raise ValueError(f"Split missing for session: {session}")
        specimen = row.get("specimen_id")
        if presence == "present" and not specimen:
            raise ValueError(f"Positive example needs a physical specimen ID: {key}")
        for kind, value in (("image hash", row["sha256"]), ("specimen", specimen)):
            if value and owners.setdefault((kind, value), split) != split:
                raise ValueError(f"{kind} crosses splits: {value}")
        groups[split].append(row)
        counts[split][presence] += 1
    return groups, {name: {cls: count[cls] for cls in CLASSES} for name, count in counts.items()}


def run(args):
    groups, counts = prepare(jsonl(args.labels),
                             json.loads(args.splits.read_text(encoding="utf-8-sig")))
    print(json.dumps(counts, indent=2), flush=True)
    for group in groups.values():
        for row in group:
            read_image(args.root, row)
    if any(not all(count.values()) for count in counts.values()):
        raise ValueError("Training requires reviewed positives and negatives in each independent split")
    if args.check_only:
        return
    if not args.output or not args.encoder_manifest:
        raise ValueError("Training requires --encoder-manifest and --output")
    if args.output.exists():
        raise ValueError(f"Choose a new training output: {args.output}")
    fit(args, groups, counts)


def fit(args, groups, counts):
    from io import BytesIO

    import numpy as np
    from vision_service.encoder import Encoder
    from vision_service.manifest import load_encoder_manifest

    spec = load_encoder_manifest(args.encoder_manifest)
    if spec.version.startswith("synthetic"):
        raise ValueError("Use a pretrained image encoder; the OpenPnP synthetic graph is a service fixture")
    encoder = Encoder(spec, providers=["CPUExecutionProvider"])
    tensors = {}
    predictions_path = getattr(args, "predictions", None)
    if predictions_path and predictions_path.exists():
        raise ValueError(f"Choose a new predictions file: {predictions_path}")

    for name in SPLITS:
        features, labels = [], []
        for index, row in enumerate(groups[name], 1):
            with Image.open(BytesIO(read_image(args.root, row))) as image:
                vector = encoder.infer(image.convert("RGB"))
            if list(vector.shape) != spec.output.shape or not np.isfinite(vector).all():
                raise ValueError(f"Encoder output does not match manifest: {row['image']}")
            features.append(vector.reshape(-1))
            labels.append(row["label"]["part_presence"] == "present")
            if predictions_path and (index % 100 == 0 or index == len(groups[name])):
                print(f"{name}: encoded {index}/{len(groups[name])}", flush=True)
        tensors[name] = np.asarray(features, dtype=np.float64), np.asarray(labels)

    features, labels = tensors["train"]
    # Balanced, L2-regularized linear least squares. The zero decision
    # threshold is fixed before evaluating the held-out images.
    mean = features.mean(axis=0)
    scale = np.maximum(features.std(axis=0), 0.01)
    design = (features - mean) / scale
    weights = np.where(labels, 0.5 / labels.sum(), 0.5 / (~labels).sum())
    root_weight = np.sqrt(weights)
    target = np.where(labels, 1.0, -1.0) * root_weight
    matrix = design * root_weight[:, None]
    ridge = 1.0
    if matrix.shape[0] < matrix.shape[1]:
        kernel = matrix @ matrix.T
        coefficients = matrix.T @ np.linalg.solve(kernel + ridge * np.eye(len(kernel)), target)
    else:
        gram = matrix.T @ matrix
        coefficients = np.linalg.solve(gram + ridge * np.eye(len(gram)), matrix.T @ target)
    metrics = {}
    predictions = []
    for name in SPLITS:
        features, labels = tensors[name]
        scores = (features - mean) / scale @ coefficients
        predicted = scores >= 0
        metrics[name] = {
            "true_positive": int((predicted & labels).sum()),
            "true_negative": int((~predicted & ~labels).sum()),
            "false_positive": int((predicted & ~labels).sum()),
            "false_negative": int((~predicted & labels).sum()),
        }
        if predictions_path:
            for row, score, label in zip(groups[name], scores, labels):
                predictions.append({"image": row["image"], "source_image": row.get("source_image"),
                                    "split": name, "score": float(score), "present": bool(label)})

    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=args.output.parent, suffix=".npz", delete=False) as stream:
        tmp = Path(stream.name)
        np.savez_compressed(stream, coefficients=coefficients, mean=mean, scale=scale,
                            report=json.dumps({"encoder_version": spec.version,
                                               "counts": counts, "metrics": metrics,
                                               "task": "bottom-vision-presence"}))
    try:
        # Keep a completed result from another invocation intact.
        args.output.hardlink_to(tmp)
    finally:
        tmp.unlink(missing_ok=True)
    if predictions_path:
        with predictions_path.open("x", encoding="utf-8") as stream:
            for row in predictions:
                stream.write(json.dumps(row) + "\n")
    print(json.dumps(metrics, indent=2))
