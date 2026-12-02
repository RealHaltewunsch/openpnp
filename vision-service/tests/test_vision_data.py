"""Regression tests for the photo label and training boundary."""

from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PIL import Image

from vision_data.__main__ import catalog, import_review, jsonl, validate_label, write_jsonl
from vision_data.training import prepare, run


class PhotoLabelTest(unittest.TestCase):
    def test_operator_and_imported_decisions_share_review_path(self):
        with TemporaryDirectory() as temp:
            folder = Path(temp)
            photos = folder / "photos"
            photos.mkdir()
            for name in ("bare.png", "other.png"):
                Image.new("RGB", (32, 24)).save(photos / name)
            (photos / "session.json").write_text(
                '{"label_source":"operator","state":"bare_nozzle"}', encoding="utf-8")
            write_jsonl(photos / "frames.jsonl", [
                {"image": "bare.png", "state": "bare_nozzle", "part_present": False,
                 "reported_tip_id": "wrong"},
            ])
            rows = list(catalog(photos))
            self.assertEqual(rows[0]["operator_label"]["part_presence"], "absent")
            self.assertIsNone(rows[0]["operator_label"]["tip_label"])
            self.assertIsNone(rows[1]["operator_label"])
            decisions = [
                {"image": row["image"], "sha256": row["sha256"], "reviewer": "test",
                 "label_source": source, "label": {"part_presence": "present"}}
                for row, source in zip(rows, ("operator", "imported"))
            ]
            args = SimpleNamespace(root=photos, catalog=folder / "catalog.jsonl",
                                   decisions=folder / "decisions.jsonl", proposals=None,
                                   output=folder / "reviewed.jsonl")
            write_jsonl(args.catalog, rows)
            write_jsonl(args.decisions, decisions)
            import_review(args)
            reviewed = jsonl(args.output)
            self.assertEqual([row["label"]["part_presence"] for row in reviewed],
                             ["absent", "present"])
            self.assertEqual([row["status"] for row in reviewed], ["reviewed", "reviewed"])

            Image.new("RGB", (16, 16)).save(photos / "other.png")
            with self.assertRaisesRegex(ValueError, "Source image changed"):
                import_review(args)
            self.assertEqual(jsonl(args.output), reviewed)

    def test_pose_requires_visible_part_and_in_bounds_center(self):
        pose = {"center_px": [5, 6], "size_px": [4, 2], "angle_deg": 90, "ambiguity": "180"}
        for presence in ("absent", "unclear"):
            with self.assertRaisesRegex(ValueError, "Invalid part pose"):
                validate_label({"part_presence": presence, "pose": pose}, [12, 12])
        self.assertEqual(validate_label({"part_presence": "present", "pose": pose}, [12, 12])["pose"],
                         pose)
        with self.assertRaisesRegex(ValueError, "Invalid part pose"):
            validate_label({"part_presence": "present", "pose": pose | {"center_px": [12, 5]}},
                           [12, 12])


class SplitTest(unittest.TestCase):
    def test_only_reviewed_rows_with_disjoint_sessions_and_specimens(self):
        groups = {"a": "train", "b": "validation", "c": "test"}
        first = {"image": "1.png", "session_id": "a", "sha256": "1", "status": "reviewed",
                 "specimen_id": "part-001", "reviewer": "test", "size_px": [12, 12],
                 "label": {"part_presence": "present"}}
        second = first | {"session_id": "b", "image": "2.png", "sha256": "2"}
        with self.assertRaisesRegex(ValueError, "specimen crosses splits"):
            prepare([first, second], groups)
        with self.assertRaisesRegex(ValueError, "Unreviewed label"):
            prepare([first | {"status": "proposed"}], groups)
        with self.assertRaisesRegex(ValueError, "image hash crosses splits"):
            prepare([first, second | {"sha256": "1", "specimen_id": "part-002"}], groups)
        _, counts = prepare([first, second | {"label": {"part_presence": "unclear"}}], groups)
        self.assertEqual(counts["train"], {"absent": 0, "present": 1})
        self.assertEqual(counts["validation"], {"absent": 0, "present": 0})


class TrainingTest(unittest.TestCase):
    def test_fits_only_after_split_preflight_and_saves_metrics(self):
        import json
        import numpy as np

        with TemporaryDirectory() as temp:
            folder = Path(temp)
            photos = folder / "photos"
            split_names = ("train", "validation", "test")
            splits = {f"session-{i}": name for i, name in enumerate(split_names)}
            for i, session in enumerate(splits):
                group = photos / session
                group.mkdir(parents=True)
                Image.new("RGB", (10, 10), (15 + i, 0, 0)).save(group / "absent.png")
                Image.new("RGB", (10, 10), (225 + i, 0, 0)).save(group / "present.png")
            rows = []
            for row in catalog(photos):
                presence = Path(row["image"]).stem
                rows.append(row | {"status": "reviewed", "reviewer": "test",
                                   "specimen_id": row["image"],
                                   "label": {"part_presence": presence}})
            labels = folder / "labels.jsonl"
            write_jsonl(labels, rows)
            split_file = folder / "splits.json"
            split_file.write_text(json.dumps(splits), encoding="utf-8")
            output = folder / "result.npz"
            args = SimpleNamespace(root=photos, labels=labels, splits=split_file, output=output,
                                   check_only=False, encoder_manifest=folder / "manifest.json")
            spec = SimpleNamespace(version="encoder-test", output=SimpleNamespace(shape=[1, 1]))
            with patch("vision_service.manifest.load_encoder_manifest", return_value=spec), \
                    patch("vision_service.encoder.Encoder") as encoder:
                encoder.return_value.infer.side_effect = lambda image: np.array(
                    [[image.getpixel((0, 0))[0] / 255.0]], dtype=np.float32)
                run(args)
            with np.load(output) as result:
                metrics = json.loads(result["report"].item())["metrics"]
                self.assertEqual(metrics["test"], {"true_positive": 1, "true_negative": 1,
                                                    "false_positive": 0, "false_negative": 0})


if __name__ == "__main__":
    unittest.main()
