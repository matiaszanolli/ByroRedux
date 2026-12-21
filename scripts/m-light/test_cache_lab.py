"""Contract checks for the radiance cache measurement metrics (RCG-LOD-002, RCG-VAL-003, RCG-UPD-002)."""
import math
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


class LevelBoundaryTests(unittest.TestCase):
    def test_the_constants_come_out_of_the_generated_include(self):
        text = "#define RADIANCE_CACHE_LEVEL_BIAS 350.0\n#define RADIANCE_CACHE_LOGARITHM_BASE 4.0\n"
        self.assertEqual(cache_lab.level_constants(text), (350.0, 4.0))
        with self.assertRaises(ValueError):
            cache_lab.level_constants("#define RADIANCE_CACHE_LEVEL_BIAS 350.0\n")

    def test_the_real_include_matches_the_level_scheme_the_gate_assumes(self):
        include = Path(__file__).resolve().parents[2] / "crates/renderer/shaders/include/shader_constants.glsl"
        bias, base = cache_lab.level_constants(include.read_text())
        self.assertEqual([d for _, d in cache_lab.level_boundaries(bias, base, 4)], [1400.0, 5600.0, 22400.0])

    def test_a_level_starts_where_the_log_distance_reaches_it(self):
        self.assertEqual(cache_lab.level_boundaries(350.0, 4.0, 3), [(1, 1400.0), (2, 5600.0)])

    def test_the_horizon_is_the_image_centre_and_the_foot_of_the_frame_is_half_a_fov_below_it(self):
        # eye 1, point at 45 degrees below the horizon, 90 degree field of view: the last row.
        self.assertAlmostEqual(cache_lab.plane_row(math.sqrt(2.0), 1.0, 100, fov_y=math.pi / 2), 100.0)
        # Very far away the plane meets the horizon.
        self.assertAlmostEqual(cache_lab.plane_row(1e9, 1.0, 100, fov_y=math.pi / 2), 50.0, places=3)

    def test_a_pitch_down_moves_the_horizon_up(self):
        level = cache_lab.plane_row(1e9, 1.0, 100, fov_y=math.pi / 2)
        pitched = cache_lab.plane_row(1e9, 1.0, 100, fov_y=math.pi / 2, pitch=math.radians(10))
        self.assertLess(pitched, level)

    def test_nearer_points_lie_lower_in_the_frame(self):
        rows = [cache_lab.plane_row(d, 2.0, 720) for d in (30.0, 100.0, 1000.0, 10000.0)]
        self.assertEqual(rows, sorted(rows, reverse=True))

    def test_a_point_closer_than_the_eye_is_refused(self):
        with self.assertRaises(ValueError):
            cache_lab.plane_row(1.0, 2.0, 720)

    def test_the_smear_narrows_with_distance(self):
        _, near_gap = cache_lab.boundary_window(1400.0, 210.0, 1080)
        _, far_gap = cache_lab.boundary_window(5600.0, 210.0, 1080)
        self.assertGreater(near_gap, far_gap)
        self.assertGreater(far_gap, 0.0)

    def test_the_jump_of_a_sloped_profile_with_a_step_is_the_step(self):
        x = np.arange(400, dtype=np.float64)
        profile = 1.0 + 0.001 * x
        profile[200:] += 0.03
        jump, rms = cache_lab.boundary_jump(profile, 199.5, 6.0, 20)
        self.assertAlmostEqual(jump, 0.03, places=6)
        self.assertLess(rms, 1e-9)

    def test_a_pure_slope_has_no_jump(self):
        profile = 1.0 + 0.002 * np.arange(300, dtype=np.float64)
        self.assertAlmostEqual(cache_lab.boundary_jump(profile, 150.0, 5.0, 15)[0], 0.0, places=9)

    def test_a_window_off_the_profile_is_refused(self):
        with self.assertRaises(ValueError):
            cache_lab.boundary_jump(np.ones(40), 5.0, 4.0, 12)
        with self.assertRaises(ValueError):
            cache_lab.boundary_jump(np.ones(40), 35.0, 4.0, 12)

    def test_the_null_jumps_skip_the_boundaries_and_read_zero_on_a_slope(self):
        profile = 1.0 + 0.002 * np.arange(300, dtype=np.float64)
        null = cache_lab.null_jumps(profile, 0, 299, 5.0, 15, avoid=[150.0])
        self.assertGreater(null.size, 100)
        self.assertLess(float(np.abs(null).max()), 1e-9)
        everywhere = cache_lab.null_jumps(profile, 0, 299, 5.0, 15, avoid=[])
        self.assertGreater(everywhere.size, null.size)

    def test_noise_sets_the_null_spread_a_real_step_stands_above(self):
        rng = np.random.default_rng(7)
        profile = 1.0 + 0.0005 * rng.standard_normal(400)
        profile[250:] += 0.01
        null = cache_lab.null_jumps(profile, 0, 399, 4.0, 15, avoid=[249.5])
        jump, _ = cache_lab.boundary_jump(profile, 249.5, 4.0, 15)
        self.assertGreater(jump, 5 * float(np.abs(null).max()))


if __name__ == "__main__":
    unittest.main()
