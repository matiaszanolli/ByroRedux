"""Contract checks for the radiance cache measurement metrics (RCG-LOD-002, RCG-VAL-003, RCG-UPD-002)."""
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cache_lab


class LevelStepTests(unittest.TestCase):
    def test_a_smooth_ramp_reads_one(self):
        ratio, _ = cache_lab.level_step(np.linspace(1.0, 2.0, 64))
        self.assertAlmostEqual(ratio, 1.0, places=6)

    def test_a_perspective_curve_stays_near_one(self):
        # 1/d falls off smoothly down the view; no step, so no outlier.
        ratio, _ = cache_lab.level_step(1.0 / np.linspace(1.0, 8.0, 200))
        self.assertLess(ratio, 1.2)

    def test_a_step_is_found_where_it_is(self):
        profile = np.linspace(1.0, 2.0, 64)
        profile[40:] += 0.5
        ratio, index = cache_lab.level_step(profile)
        self.assertEqual(index, 39)  # between samples 39 and 40
        self.assertGreater(ratio, 10.0)

    def test_a_step_ratio_scales_with_its_height(self):
        small = np.linspace(1.0, 2.0, 64)
        large = small.copy()
        small[30:] += 0.05
        large[30:] += 0.5
        self.assertGreater(cache_lab.level_step(large)[0], cache_lab.level_step(small)[0])

    def test_a_flat_profile_does_not_divide_by_zero(self):
        ratio, _ = cache_lab.level_step(np.full(32, 3.0))
        self.assertEqual(ratio, 0.0)

    def test_a_profile_too_short_is_refused(self):
        with self.assertRaises(ValueError):
            cache_lab.level_step(np.ones(5))


class TemporalVarianceTests(unittest.TestCase):
    def test_a_constant_stack_has_no_variance(self):
        frames = [np.full((4, 4), 2.0) for _ in range(8)]
        self.assertEqual(cache_lab.relative_temporal_variance(frames, np.ones((4, 4), bool)), 0.0)

    def test_the_variance_is_relative_to_the_mean(self):
        rng = np.random.default_rng(1)
        base = rng.normal(0.0, 0.1, size=(64, 8, 8))
        dim = [1.0 + b for b in base]
        bright = [10.0 * (1.0 + b) for b in base]
        mask = np.ones((8, 8), bool)
        self.assertAlmostEqual(cache_lab.relative_temporal_variance(dim, mask),
                               cache_lab.relative_temporal_variance(bright, mask), places=9)

    def test_only_the_mask_counts(self):
        a = np.ones((2, 2)); b = np.ones((2, 2)); b[0, 0] = 5.0
        mask = np.array([[False, True], [True, True]])
        self.assertEqual(cache_lab.relative_temporal_variance([a, b], mask), 0.0)

    def test_an_all_black_mask_is_refused(self):
        with self.assertRaises(ValueError):
            cache_lab.relative_temporal_variance([np.zeros((2, 2))] * 3, np.ones((2, 2), bool))


class ConvergenceTests(unittest.TestCase):
    def test_the_first_frame_it_stays_inside_the_band(self):
        samples = [(1, 0.2), (2, 0.6), (4, 0.93), (8, 1.04), (16, 0.99)]
        self.assertEqual(cache_lab.frames_to_within(samples, 1.0, 0.10), 4)

    def test_leaving_the_band_again_restarts_the_count(self):
        samples = [(1, 1.0), (2, 1.01), (4, 1.4), (8, 1.02), (16, 1.0)]
        self.assertEqual(cache_lab.frames_to_within(samples, 1.0, 0.05), 8)

    def test_a_run_that_ends_outside_never_converged(self):
        self.assertIsNone(cache_lab.frames_to_within([(1, 1.0), (2, 1.0), (4, 1.5)], 1.0, 0.05))

    def test_a_zero_converged_value_is_refused(self):
        with self.assertRaises(ValueError):
            cache_lab.frames_to_within([(1, 0.0)], 0.0, 0.05)


if __name__ == "__main__":
    unittest.main()
