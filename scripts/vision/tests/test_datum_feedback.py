import unittest

import numpy as np
from PIL import Image

from datum_training import HEATMAP_PX
from mine_datum import apply_review, issues_for, shifted_row


class DatumFeedbackTest(unittest.TestCase):
    def setUp(self):
        points = [[224, 224], [58, 140], [390, 140], [58, 390], [390, 390]]
        self.row = {"crop_origin_px": [1328, 568], "xy_input_px": points,
                    "landmarks": {f"FID{i}": 1 for i in range(1, 6)}}
        self.logits = np.full((5, HEATMAP_PX, HEATMAP_PX), -5.0)
        for channel, (x, y) in zip(self.logits, points):
            channel[y // 2, x // 2] = 4

    def test_detects_false_homing_and_does_not_change_other_marks(self):
        self.row["landmarks"]["FID1"] = 0
        issues = issues_for(self.logits, self.row)
        self.assertEqual(issues, {"FID1": (5, "false_acceptance")})
        confirmed = apply_review(self.row, issues, {"FID1": "covered"})
        self.assertEqual(confirmed["landmarks"], self.row["landmarks"])
        self.assertEqual(confirmed["training_weights"], {"FID1": 3.0})
        uncertain = apply_review(self.row, issues, {"FID1": "unclear"})
        self.assertEqual(uncertain["landmarks"]["FID1"], -1)
        self.assertEqual(uncertain["landmarks"]["FID2"], 1)
        self.assertFalse(uncertain["training_weights"])

    def test_shift_preserves_source_coordinate_and_search_radius(self):
        image = Image.new("RGB", (3681, 2160))
        shifted = shifted_row(self.row, (68, 0), image)
        self.assertEqual(shifted["crop_origin_px"], [1396, 568])
        self.assertAlmostEqual(shifted["xy_input_px"][0][0], 224 - 68 * 448 / 1024)
        self.assertIsNone(shifted_row(self.row, (120, 0), image))


if __name__ == "__main__":
    unittest.main()
