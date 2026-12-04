import unittest

import numpy as np
from PIL import Image, ImageDraw

from datum_decode import decode, geometry, refine_homing
from datum_training import HEATMAP_PX, MARKS


class DatumDecodeTest(unittest.TestCase):
    def setUp(self):
        self.maps = np.full((len(MARKS), HEATMAP_PX, HEATMAP_PX), -5.0)
        self.correct = [(112, 112), (29, 70), (195, 70), (29, 195), (195, 195)]
        for field, (x, y) in zip(self.maps, self.correct):
            field[y, x] = 4

    def test_stronger_peak_in_another_corner_is_ignored(self):
        self.maps[1, 195, 195] = 8
        self.maps[3, 70, 29] = 9
        locations, _, found = decode(self.maps)
        np.testing.assert_array_equal(locations, np.asarray(self.correct) * 2)
        self.assertIsNotNone(geometry(locations, found))

    def test_cover_is_not_overridden_by_plausible_geometry(self):
        self.maps[0, 112, 112] = -5
        self.maps[0, 70, 195] = 9
        locations, _, found = decode(self.maps)
        self.assertFalse(found[0])
        self.assertIsNotNone(geometry(locations, found))

    def test_inconsistent_corners_are_rejected(self):
        locations, _, found = decode(self.maps)
        locations[4, 0] += 45
        self.assertIsNone(geometry(locations, found))

    def test_missing_corner_rejects_pose_even_if_homing_is_visible(self):
        self.maps[2] = -5
        locations, _, found = decode(self.maps)
        self.assertTrue(found[0])
        self.assertIsNone(geometry(locations, found))

    def test_refine_moves_toward_pad_center_and_leaves_blank_image_alone(self):
        image = Image.new("L", (128, 128), 25)
        estimate = np.array([63.0, 62.0])
        np.testing.assert_array_equal(refine_homing(image, estimate), estimate)
        ImageDraw.Draw(image).ellipse((45, 45, 83, 83), fill=210)
        expected = np.array([64.0, 64.0])
        self.assertLess(np.linalg.norm(refine_homing(image, estimate) - expected),
                        np.linalg.norm(estimate - expected))


if __name__ == "__main__":
    unittest.main()
