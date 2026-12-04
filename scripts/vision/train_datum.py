"""Train and export the Datum PCB landmark pilot. See docs/DATUM-PCB-TRAINING.md."""
import argparse
from collections import Counter
import json
from pathlib import Path

import numpy as np
from PIL import Image
import torch
from torch import nn
from torch.nn import functional as F
from torch.utils.data import DataLoader, Dataset, WeightedRandomSampler

from datum_training import (CROP_PX, HEATMAP_PX, INPUT_PX, MARKS, affine,
                            read_jsonl)

from datum_decode import HOMING_WINDOW, decode, geometry

VISIBLE_THRESHOLD = .5


class Captures(Dataset):
    def __init__(self, path, split):
        self.samples = []
        self.training = split == "train"
        for row in read_jsonl(path):
            if row["split"] != split:
                continue
            states = [row["landmarks"][mark] for mark in MARKS]
            if max(states) < 0:
                continue
            weights = row.get("training_weights", {}) if self.training else {}
            self.samples.append((path.parent / row["crop"], states, row["xy_input_px"],
                                 row.get("cohort", "rgb"), [weights.get(mark, 1) for mark in MARKS],
                                 "feedback_offset_px" in row))
        center_states = {sample[1][0] for sample in self.samples}
        if not {0, 1} <= center_states or not any(all(s == 1 for s in row[1][1:])
                                                 for row in self.samples):
            raise ValueError(f"{split} must contain visible and covered FID1 and usable PCB corners")
        self.grid = np.arange(HEATMAP_PX, dtype=np.float32)

    def limit(self, count):
        """Keep coverage of both center states in a small smoke run."""
        self.samples.sort(key=lambda row: row[1][0])
        indices = np.linspace(0, len(self.samples)-1, count).round().astype(int)
        self.samples = [self.samples[i] for i in indices]

    def balanced_sampler(self):
        counts = Counter(row[3] for row in self.samples)
        weights = [1 / counts[row[3]] for row in self.samples]
        return WeightedRandomSampler(weights, num_samples=len(self), replacement=True)

    def __len__(self):
        return len(self.samples)

    def __getitem__(self, index):
        path, states, xy, _, weights, shifted = self.samples[index]
        with Image.open(path) as image:
            if image.size != (INPUT_PX, INPUT_PX):
                raise ValueError(f"Wrong prepared image size: {path}")
            image = image.convert("RGB")
            angle = np.random.uniform(-5, 5) if self.training and not shifted else 0
            if angle:
                image = image.rotate(angle, resample=Image.Resampling.BILINEAR)
            pixels = np.array(image, dtype=np.float32) / 255
        xy = np.array(xy, dtype=np.float32)
        states = np.array(states)
        if self.training:
            radians = np.deg2rad(angle)
            cosine, sine = np.cos(radians), np.sin(radians)
            rotation = np.array([[cosine, -sine], [sine, cosine]])
            midpoint = (INPUT_PX - 1) / 2
            xy = (xy - midpoint) @ rotation + midpoint
            dx, dy = (0, 0) if shifted else np.random.randint(-20, 21, size=2)
            padded = np.pad(pixels, ((20, 20), (20, 20), (0, 0)), mode="edge")
            pixels = padded[20-dy:20-dy+INPUT_PX, 20-dx:20-dx+INPUT_PX]
            pixels = np.clip(pixels * np.random.uniform(.8, 1.2, size=3), 0, 1)
            xy += [dx, dy]
            states[(states == 1) & ((xy < 0) | (xy >= INPUT_PX)).any(axis=1)] = -1
        dx = self.grid[None, :] - xy[:, 0:1] / 2
        dy = self.grid[None, :] - xy[:, 1:2] / 2
        targets = np.exp(-(dy[:, :, None] ** 2 + dx[:, None, :] ** 2) / 8)
        targets *= (states == 1)[:, None, None]
        return (torch.from_numpy(pixels.transpose(2, 0, 1).astype(np.float32)),
                torch.from_numpy(targets.astype(np.float32)), torch.from_numpy(states),
                torch.from_numpy(xy), torch.tensor(weights, dtype=torch.float32))


def conv(inputs, outputs, stride=1):
    return nn.Sequential(nn.Conv2d(inputs, outputs, 3, stride, 1, bias=False),
                         nn.BatchNorm2d(outputs), nn.ReLU())


class DatumModel(nn.Module):
    def __init__(self):
        super().__init__()
        self.detail = nn.Sequential(conv(3, 16, 2), conv(16, 16))
        self.context = nn.Sequential(conv(16, 32, 2), conv(32, 48, 2),
                                     conv(48, 48), conv(48, 48))
        self.keypoints = nn.Sequential(conv(64, 24), nn.Conv2d(24, len(MARKS), 1))

    def forward(self, image):
        detail = self.detail(image)
        context = F.interpolate(self.context(detail), scale_factor=4, mode="nearest")
        return self.keypoints(torch.cat((detail, context), dim=1))


def loss_for(logits, targets, states, mark_weights):
    loss = F.binary_cross_entropy_with_logits(logits, targets, reduction="none")
    weights = ((states >= 0) * mark_weights)[..., None, None] * (1 + 100 * targets)
    return (loss * weights).sum() / weights.sum().clamp(min=1)


def homing_peak_loss(logits, targets, states, xy, window, mark_weights):
    """Train the worst competing FID1 peaks as negatives, including covered centers."""
    center = logits[:, 0]
    state = states[:, 0]
    positive = state == 1
    # The sub-pixel Gaussian still supervises localization in the main loss.
    # Suppress competing peaks well outside it, without flattening its shoulders.
    distractors = window & ((targets[:, 0] < .02) | ~positive[:, None, None])
    hardest = center.masked_fill(~distractors, -20).flatten(1).topk(8, dim=1).values
    negative_loss = F.softplus(hardest + 2).mean(dim=1) * (state >= 0)
    indices = (xy[:, 0] / 2).round().long().clamp(0, HEATMAP_PX - 1)
    peak = center[torch.arange(len(center), device=center.device), indices[:, 1], indices[:, 0]]
    positive_loss = F.softplus(2 - peak) * positive
    weights = mark_weights[:, 0]
    return ((negative_loss + positive_loss) * weights).sum() / (
        ((state >= 0) * weights).sum().clamp(min=1))


@torch.no_grad()
def validate(model, loader, device):
    model.eval()
    errors = [[] for _ in MARKS]
    missed = np.zeros(len(MARKS), dtype=int)
    visible = np.zeros(len(MARKS), dtype=int)
    covered = false_homing = geometry_count = rejected_geometry = 0
    inferred_center_error = []
    geometry_scales = []
    geometry_angle_errors = []
    geometry_scale_errors = []
    for pixels, _, states, xy, _ in loader:
        maps = model(pixels.to(device)).cpu().numpy()
        locations, _, detected = map(np.array, zip(*(decode(sample) for sample in maps)))
        present = states.numpy() == 1
        visible += present.sum(axis=0)
        missed += (present & ~detected).sum(axis=0)
        covered += int((states[:, 0] == 0).sum())
        false_homing += int(((states[:, 0].numpy() == 0) & detected[:, 0]).sum())
        distance = np.linalg.norm(locations - xy.numpy(), axis=2) * CROP_PX / INPUT_PX
        for index, values in enumerate(distance.T):
            errors[index].extend(values[(present & detected)[:, index]].tolist())
        for loc, found, labels, expected in zip(locations, detected, present, xy.numpy()):
            if labels[1:].all():
                fit = geometry(loc, found)
                if fit is None:
                    rejected_geometry += 1
                    continue
                geometry_count += 1
                transform, predicted = fit
                reference, _ = affine(expected * CROP_PX / INPUT_PX)
                scales = np.linalg.norm(transform[:2], axis=1)
                reference_scales = np.linalg.norm(reference[:2], axis=1)
                geometry_scales.append(scales)
                geometry_scale_errors.append(np.abs(scales / reference_scales - 1) * 100)
                angle = np.arctan2(transform[0, 1], transform[0, 0])
                ref_angle = np.arctan2(reference[0, 1], reference[0, 0])
                delta = (angle - ref_angle + np.pi) % (2 * np.pi) - np.pi
                geometry_angle_errors.append(np.abs(np.rad2deg(delta)))
                if labels[0]:
                    inferred_center_error.append(float(np.linalg.norm(
                        predicted[0] - expected[0] * CROP_PX / INPUT_PX)))
    return {
        "landmarks": {mark: {"visible": int(n), "missed": int(miss),
                            "p95_error_source_px": float(np.percentile(err, 95)) if err else None}
                      for mark, n, miss, err in zip(MARKS, visible, missed, errors)},
        "covered_fid1": covered, "false_homing": false_homing,
        "geometry_frames": geometry_count, "geometry_rejected": rejected_geometry,
        "median_pixels_per_mm_xy": np.median(geometry_scales, axis=0).tolist() if geometry_scales else None,
        "geometry_scale_error_p95_percent_xy": (np.percentile(geometry_scale_errors, 95, axis=0).tolist()
                                                if geometry_scale_errors else None),
        "geometry_rotation_error_p95_deg": (float(np.percentile(geometry_angle_errors, 95))
                                            if geometry_angle_errors else None),
        "geometry_center_p95_source_px": (float(np.percentile(inferred_center_error, 95))
                                         if inferred_center_error else None),
    }


def export(model, path):
    import onnxruntime as ort

    model = model.cpu().eval()
    image = torch.zeros((1, 3, INPUT_PX, INPUT_PX))
    torch.onnx.export(model, image, str(path), input_names=["image"],
                      output_names=["landmark_logits"], opset_version=17, dynamo=False)
    from_onnx, = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"]).run(
        None, {"image": image.numpy()})
    with torch.no_grad():
        np.testing.assert_allclose(from_onnx, model(image).numpy(), rtol=1e-4, atol=1e-4)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--labels", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--epochs", type=int, default=30)
    parser.add_argument("--batch-size", type=int, default=8)
    parser.add_argument("--device", choices=("mps", "cpu"), default="mps")
    parser.add_argument("--resume-weights", type=Path)
    parser.add_argument("--learning-rate", type=float, default=.001)
    parser.add_argument("--homing-peak-weight", type=float, default=0,
                        help="Fine-tune with extra loss on competing and covered FID1 peaks")
    parser.add_argument("--all-training-images", action="store_true",
                        help="Show each usable training image once per epoch")
    parser.add_argument("--smoke", action="store_true", help="Run one small offline train/export check")
    args = parser.parse_args()
    if args.epochs < 1 or args.batch_size < 1:
        parser.error("--epochs and --batch-size must be positive")
    if not (args.learning_rate > 0 and args.homing_peak_weight >= 0):
        parser.error("Expected positive learning rate and nonnegative homing peak weight")
    if args.device == "mps" and not torch.backends.mps.is_available():
        parser.error("MPS unavailable; use --device cpu")
    torch.manual_seed(101)
    np.random.seed(101)
    train = Captures(args.labels, "train")
    validation = Captures(args.labels, "validation")
    if args.smoke:
        train.limit(8)
        validation.limit(8)
    args.output.mkdir(parents=True, exist_ok=False)
    model = DatumModel().to(args.device)
    if args.resume_weights:
        model.load_state_dict(torch.load(args.resume_weights, map_location="cpu", weights_only=True))
    optimizer = torch.optim.AdamW(model.parameters(), lr=args.learning_rate)
    window = torch.from_numpy(HOMING_WINDOW).to(args.device)
    sampler = None if args.all_training_images else train.balanced_sampler()
    batches = DataLoader(train, batch_size=args.batch_size,
                         sampler=sampler, shuffle=args.all_training_images)
    validation_batches = DataLoader(validation, batch_size=args.batch_size)
    with (args.output / "metrics.jsonl").open("w") as log:
        for epoch in range(1, (1 if args.smoke else args.epochs) + 1):
            model.train()
            losses = []
            for pixels, targets, states, xy, weights in batches:
                optimizer.zero_grad()
                logits = model(pixels.to(args.device))
                targets, states = targets.to(args.device), states.to(args.device)
                weights = weights.to(args.device)
                loss = loss_for(logits, targets, states, weights)
                if args.homing_peak_weight:
                    loss += args.homing_peak_weight * homing_peak_loss(
                        logits, targets, states, xy.to(args.device, dtype=torch.float32), window, weights)
                loss.backward()
                optimizer.step()
                losses.append(loss.item())
            report = {"epoch": epoch, "train_loss": float(np.mean(losses))}
            report.update(validate(model, validation_batches, args.device))
            line = json.dumps(report)
            print(line, flush=True)
            log.write(line + "\n")
            log.flush()
    torch.save(model.state_dict(), args.output / "landmarks.pt")
    export(model, args.output / "landmarks.onnx")
    (args.output / "settings.json").write_text(json.dumps({
        "landmarks": MARKS, "input_px": INPUT_PX, "heatmap_stride": 2,
        "crop_px": CROP_PX, "rgb_divisor": 255, "validation_detection_threshold": VISIBLE_THRESHOLD,
        "decoder": "datum-pcb-windowed-v1",
        "resume_weights": str(args.resume_weights.resolve()) if args.resume_weights else None,
        "homing_peak_weight": args.homing_peak_weight,
        "pilot": True, "smoke": args.smoke, "labels": str(args.labels.resolve()),
        "all_training_images": args.all_training_images, "training_images": len(train), "validation_images": len(validation),
        "training_cohorts": dict(Counter(row[3] for row in train.samples)),
    }, indent=2) + "\n")


if __name__ == "__main__":
    main()
