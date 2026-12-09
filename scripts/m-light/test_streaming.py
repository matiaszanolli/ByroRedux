"""Contract checks for the texture-streaming pin of M-LIGHT content runs
(RLT-CNT-004, RLT-CNT-005): the manifest record, the value the baseline runner
pins, and A11's refusal of a capture taken with another value.

NumPy and Mitsuba are stubbed for the import, so these run on any host:
`python3 -I -B scripts/m-light/test_streaming.py`.
"""
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
with patch.dict(sys.modules, {"numpy": MagicMock(), "mitsuba": MagicMock()}):
    import baselines
    import content
import streaming

HEADER = "scene\tconfig\tsettled_tier"


class StreamingTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)

    def dir_with(self, name, value):
        d = self.dir / name
        d.mkdir()
        if value is not None:
            streaming.record(d, value)
        return d

    # The manifest record.
    def test_record_keeps_other_lines_and_reads_back(self):
        (self.dir / streaming.MANIFEST).write_text("margin=0.01\n")
        streaming.record(self.dir, "auto")
        self.assertEqual(streaming.recorded(self.dir), "auto")
        self.assertIn("margin=0.01", (self.dir / streaming.MANIFEST).read_text())

    def test_record_refuses_to_mix_two_values_in_one_directory(self):
        streaming.record(self.dir, "off")
        with self.assertRaises(SystemExit):
            streaming.record(self.dir, "auto")

    def test_settings_refuse_an_unknown_value(self):
        with self.assertRaises(SystemExit):
            streaming.settings_toml("maybe")

    # The value the baseline runner pins.
    def pinned(self, rows, flag=None, extra_col=True):
        tsv = self.dir / "baselines.tsv"
        header = HEADER + ("\ttexture_streaming" if extra_col else "")
        tsv.write_text("\n".join([header, *rows]) + "\n")
        args = SimpleNamespace(anchors_only=tsv, exit_cost=None, texture_streaming=flag)
        with patch.object(baselines, "log"):
            return baselines.pinned_streaming(args)

    def test_a_fresh_baseline_pins_off_unless_told(self):
        args = SimpleNamespace(anchors_only=None, exit_cost=None, texture_streaming=None)
        self.assertEqual(baselines.pinned_streaming(args), "off")
        args.texture_streaming = "auto"
        self.assertEqual(baselines.pinned_streaming(args), "auto")

    def test_a_read_baseline_pins_the_value_it_records(self):
        self.assertEqual(self.pinned(["cornell\ttaa\t1\tauto"]), "auto")

    def test_a_baseline_from_before_the_record_pins_off(self):
        self.assertEqual(self.pinned(["cornell\ttaa\t1"], extra_col=False), "off")

    def test_a_flag_that_contradicts_the_baseline_is_refused(self):
        with self.assertRaises(SystemExit):
            self.pinned(["cornell\ttaa\t1\toff"], flag="auto")

    def test_a_baseline_with_two_values_is_refused(self):
        with self.assertRaises(SystemExit):
            self.pinned(["cornell\ttaa\t1\toff", "prospector\ttaa\t2\tauto"])

    # A11's refusal.
    def test_a11_compares_captures_with_the_anchor_value(self):
        anchors = self.dir_with("anchors", "off")
        capture = self.dir_with("exit", "off") / "prospector_s0.exr"
        self.assertIsNone(content.streaming_refusal(anchors, capture))

    def test_a11_refuses_and_names_both_values(self):
        anchors = self.dir_with("anchors", "off")
        capture = self.dir_with("exit", "auto") / "prospector_s0.exr"
        why = content.streaming_refusal(anchors, capture)
        self.assertIn("texture_streaming=auto", why)
        self.assertIn("texture_streaming=off", why)
        args = SimpleNamespace(anchors=anchors, capture=capture, scene="prospector")
        with patch("builtins.print"):
            self.assertEqual(content.compare(args), 2)

    def test_a11_refuses_an_unrecorded_side(self):
        anchors = self.dir_with("anchors", None)
        capture = self.dir_with("exit", "off") / "prospector_s0.exr"
        self.assertIn("records no texture_streaming", content.streaming_refusal(anchors, capture))


LOG = ("cloud_seed=0\nbench: mode=renderer-static frames=30\n"
       "rt-integrity: frame=224 sampled=1\nrt-integrity: frame=225 sampled=1\n"
       "rt-integrity: frame=289 sampled=1\nlinear-capture: wrote x.exr (1280x720, frames=64)\n")


class FrameWindowTests(unittest.TestCase):
    """The frame window beside each capture: the sampling seed follows the
    renderer's frame counter, so captures over other frames ran other seeds."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)

    def test_the_window_spans_the_first_and_last_rt_integrity_frame(self):
        self.assertEqual(streaming.frame_window(LOG), "224-289")
        self.assertIsNone(streaming.frame_window("bench: frames=30\n"))

    def test_a_window_is_keyed_per_capture_and_a_rerun_replaces_it(self):
        streaming.record(self.dir, "off")
        s0, s1 = self.dir / "scene_s0.exr", self.dir / "scene_s1.exr"
        streaming.record(self.dir, "224-289", key=streaming.frames_key(s0), replace=True)
        streaming.record(self.dir, "224-289", key=streaming.frames_key(s1), replace=True)
        streaming.record(self.dir, "230-295", key=streaming.frames_key(s0), replace=True)
        self.assertEqual(streaming.recorded(self.dir, streaming.frames_key(s0)), "230-295")
        self.assertEqual(streaming.recorded(self.dir, streaming.frames_key(s1)), "224-289")
        self.assertEqual(streaming.recorded(self.dir), "off")

    def test_the_anchor_pair_records_each_capture_window(self):
        logs = []

        def run(scene, name, extra):
            log = self.dir / f"{name}.log"
            log.write_text(LOG.replace("289", "289" if name.endswith("s0") else "290"))
            logs.append(log)
            return "bench: frames=30", log

        engine = SimpleNamespace(run=run)
        anchors = baselines.capture_anchor_pair(engine, "scene", self.dir, 0, "0,0,0", "0,0,1", 64)
        folder = anchors[0].parent
        self.assertEqual(streaming.recorded(folder, streaming.frames_key(anchors[0])), "224-289")
        self.assertEqual(streaming.recorded(folder, streaming.frames_key(anchors[1])), "224-290")

    def test_an_anchor_run_without_rt_integrity_lines_is_refused(self):
        def run(scene, name, extra):
            log = self.dir / f"{name}.log"
            log.write_text("bench: frames=30\n")
            return "bench: frames=30", log

        with self.assertRaises(SystemExit):
            baselines.capture_anchor_pair(SimpleNamespace(run=run), "scene", self.dir, 0, "0", "0", 64)

    # A11's check.
    def windows(self, anchor, capture):
        anchors, exit_dir = self.dir / "anchors", self.dir / "exit"
        anchors.mkdir()
        exit_dir.mkdir()
        if anchor:
            streaming.record(anchors, anchor, key="frames.scene_s0", replace=True)
        target = exit_dir / "scene_s0.exr"
        if capture:
            streaming.record(exit_dir, capture, key=streaming.frames_key(target), replace=True)
        return content.frame_check(anchors, target, "scene_s0.exr")

    def test_a11_accepts_the_same_window(self):
        self.assertEqual(self.windows("224-289", "224-289"), (None, "frames 224-289"))

    def test_a11_refuses_another_window_and_names_both(self):
        why, _ = self.windows("224-289", "230-295")
        self.assertIn("230-295", why)
        self.assertIn("224-289", why)

    def test_a11_reports_an_unrecorded_side_unchecked(self):
        self.assertEqual(self.windows(None, "224-289"), (None, "frames unchecked (anchor records none)"))


if __name__ == "__main__":
    unittest.main()
