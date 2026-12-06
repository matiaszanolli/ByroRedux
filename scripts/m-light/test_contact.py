"""Contract checks for the A5 contact bands' excluded-pixel bound (§2)."""
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gates


class ExcludedPixelTests(unittest.TestCase):
    def row(self, va, vb, mask):
        return gates.excluded_pixels_row("case", "band", np.array(va), np.array(vb), np.array(mask))

    def test_a_pixel_dropped_by_either_side_counts_once_and_only_inside_the_band(self):
        nan = np.nan
        row = self.row([1.0, nan, 1.0, nan, nan], [1.0, 1.0, nan, nan, nan],
                       [True, True, True, True, False])
        self.assertEqual((row.value, row.passed), (3.0, "no"))

    def test_the_band_may_lose_one_percent_and_no_more(self):
        mask = np.ones(200, dtype=bool)
        va = np.ones(200)
        va[:2] = np.nan
        self.assertEqual(self.row(va, np.ones(200), mask).passed, "yes")
        va[2] = np.nan
        self.assertEqual(self.row(va, np.ones(200), mask).passed, "no")


if __name__ == "__main__":
    unittest.main()
