"""Contract checks for the A11 content comparison."""
import io
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import content


class ContentGateTests(unittest.TestCase):
    def compare(self, anchor, capture, declarations=()):
        args = SimpleNamespace(anchors=Path("anchors"), scene="test",
                               capture=Path("candidate.exr"), declarations=None, margin=0.01)
        with (patch.object(content, "streaming_refusal", return_value=None),
              patch.object(content, "luminance", side_effect=[anchor, anchor, capture]),
              patch.object(content, "load_declarations", return_value=declarations),
              redirect_stdout(io.StringIO())):
            return content.compare(args)

    def test_detects_a_change_in_the_partial_bottom_tile(self):
        anchor = np.ones((33, 32))
        capture = anchor.copy()
        capture[-1, :] *= 1.2
        self.assertEqual(self.compare(anchor, capture), 1)

    def test_declaration_caps_mean_and_p95_change(self):
        anchor = np.ones((32, 32))
        declaration = content.Declaration("test", 0, 0, 0, 0, "brighter", 0.04, 0.0, "")
        self.assertEqual(self.compare(anchor, anchor * 1.03, [declaration]), 0)
        hotspot = anchor.copy()
        hotspot[:2, :] *= 1.5
        self.assertEqual(self.compare(anchor, hotspot, [declaration]), 1)


class SeedPairingTests(unittest.TestCase):
    """A capture is compared with the anchor of its own seed (`--seed`)."""

    def compare(self, images, capture="candidate.exr", **extra):
        args = SimpleNamespace(anchors=Path("anchors"), scene="test", capture=Path(capture),
                               declarations=None, margin=0.01, **extra)
        out = io.StringIO()
        with (patch.object(content, "streaming_refusal", return_value=None),
              patch.object(content, "luminance", side_effect=lambda path: images[Path(path).name]),
              patch.object(content, "load_declarations", return_value=[]),
              redirect_stdout(out)):
            return content.compare(args), out.getvalue()

    @staticmethod
    def sparse(base, pixels):
        image = base.copy()
        image.flat[pixels] = 1.5
        return image

    def seed_pair(self):
        # Seed 1 differs from seed 0 on 4 % of one tile; the seed 1 capture adds 2 %
        # elsewhere, as a second process does. Each set alone stays under the tile's
        # 95th percentile; together they pass it.
        anchor_s0 = np.ones((32, 32))
        anchor_s1 = self.sparse(anchor_s0, np.arange(0, 41))
        capture = self.sparse(anchor_s1, np.arange(500, 520))
        return {"test_s0.exr": anchor_s0, "test_s1.exr": anchor_s1, "candidate.exr": capture}

    def test_a_seed_1_capture_passes_against_the_seed_1_anchor(self):
        status, out = self.compare(self.seed_pair(), seed=1)
        self.assertEqual(status, 0, out)
        self.assertIn("seed 1", out)

    def test_the_same_capture_fails_against_the_seed_0_anchor(self):
        status, _ = self.compare(self.seed_pair(), seed=0)
        self.assertEqual(status, 1)

    def test_the_seed_defaults_to_0(self):
        status, out = self.compare(self.seed_pair())
        self.assertEqual(status, 1)
        self.assertIn("seed 0", out)

    def test_a_capture_named_for_another_seed_is_refused(self):
        images = self.seed_pair()
        status, out = self.compare(images, capture="cap/test_s1.exr", seed=0)
        self.assertEqual(status, 2)
        self.assertIn("--seed 1", out)
        status, _ = self.compare(images, capture="cap/test_s1.exr", seed=1)
        self.assertEqual(status, 0)

    def test_a_capture_over_other_frames_is_refused(self):
        with patch.object(content, "frame_check", return_value=("ran frames 230-295", "")):
            status, out = self.compare(self.seed_pair(), seed=1)
        self.assertEqual(status, 2)
        self.assertIn("230-295", out)

    def test_the_summary_names_the_frame_check(self):
        status, out = self.compare(self.seed_pair(), seed=1)
        self.assertEqual(status, 0, out)
        self.assertIn("frames unchecked", out)

    def test_a_seed_without_an_anchor_pair_is_rejected(self):
        with self.assertRaises(SystemExit):
            self.compare(self.seed_pair(), seed=2)


if __name__ == "__main__":
    unittest.main()
