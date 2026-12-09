"""Contract checks for the baseline runner's engine runs (`baselines.Engine.run`).

A stand-in engine replaces the real one, and NumPy and Mitsuba are stubbed for
the import, so these run on any host: `python3 -I -B scripts/m-light/test_baselines.py`.
"""
import os
import stat
import subprocess  # noqa: F401  (imported before the sys.modules patch below)
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
with patch.dict(sys.modules, {"numpy": MagicMock(), "mitsuba": MagicMock()}):
    import baselines

# Writes STUB_BODY to the output of each flag listed in STUB_WRITES, copies the settings file
# it was given to STUB_SETTINGS_COPY when set, appends its BYRO_HOUR and arguments to
# STUB_ARGS_LOG when set, then exits STUB_EXIT.
STUB_ENGINE = """#!/usr/bin/env bash
echo "bench: entities=5 wall_ms=1.0"
if [[ -n "${STUB_SETTINGS_COPY:-}" ]]; then cp "$BYROREDUX_SETTINGS_PATH" "$STUB_SETTINGS_COPY"; fi
if [[ -n "${STUB_ARGS_LOG:-}" ]]; then echo "BYRO_HOUR=${BYRO_HOUR:-} $*" >> "$STUB_ARGS_LOG"; fi
while (( $# > 1 )); do
    if [[ " $STUB_WRITES " == *" $1 "* ]]; then printf '%s' "$STUB_BODY" > "$2"; fi
    shift
done
exit "$STUB_EXIT"
"""
BOTH = "--linear-capture --material-dump"


class EngineRunTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)
        binary = self.dir / "engine"
        binary.write_text(STUB_ENGINE)
        binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
        self.engine = baselines.Engine(binary, self.dir / "out", "off")
        self.exr = self.dir / "anchor.exr"
        self.dump = self.dir / "materials.tsv"
        # What an earlier run left in a reused --out.
        self.exr.write_text("earlier")
        self.dump.write_text("earlier")

    def run_engine(self, writes=BOTH, status=0, body="fresh", extra=None):
        if extra is None:
            extra = ["--linear-capture", str(self.exr), "--material-dump", str(self.dump)]
        env = {"STUB_WRITES": writes, "STUB_EXIT": str(status), "STUB_BODY": body}
        with (patch.dict(os.environ, env),
              patch.object(baselines, "scene_spec", return_value=(self.dir, [], 1))):
            return self.engine.run("scene", "name", extra)

    def assert_rejected(self, message, **kwargs):
        with self.assertRaises(SystemExit) as raised:
            self.run_engine(**kwargs)
        self.assertIn(message, str(raised.exception))

    def test_a_run_that_writes_its_files_passes(self):
        line, _ = self.run_engine()
        self.assertTrue(line.startswith("bench:"))
        self.assertEqual((self.exr.read_text(), self.dump.read_text()), ("fresh", "fresh"))

    def test_a_failing_exit_status_is_rejected_even_with_fresh_files(self):
        self.assert_rejected("the engine exited 1", status=1)

    def test_a_failing_exit_status_rejects_a_run_with_no_output_files(self):
        self.assert_rejected("the engine exited 3", status=3, writes="", extra=[])

    def test_an_earlier_capture_cannot_stand_in_for_a_missing_one(self):
        self.assert_rejected(f"wrote no {self.exr}", writes="--material-dump")
        self.assertFalse(self.exr.exists())

    def test_an_earlier_material_dump_cannot_stand_in_for_a_missing_one(self):
        self.assert_rejected(f"wrote no {self.dump}", writes="--linear-capture")
        self.assertFalse(self.dump.exists())

    def test_an_empty_output_is_rejected(self):
        self.assert_rejected(f"wrote no {self.exr}", body="")

    def test_every_run_pins_texture_streaming(self):
        copy = self.dir / "settings-seen.toml"
        with patch.dict(os.environ, {"STUB_SETTINGS_COPY": str(copy)}):
            self.run_engine()
        self.assertIn('"render.texture_streaming" = "off"', copy.read_text())

    def test_a_timing_run_leaves_other_files_alone(self):
        self.run_engine(writes="", extra=["--bench-frames", "1"])
        self.assertEqual(self.exr.read_text(), "earlier")

    def test_a_scene_runs_with_its_environment(self):
        args_log = self.dir / "args.log"
        with (patch.dict(os.environ, {"STUB_ARGS_LOG": str(args_log)}),
              patch.object(baselines, "scene_env", return_value={"BYRO_HOUR": "14"})):
            self.run_engine()
        self.assertTrue(args_log.read_text().startswith("BYRO_HOUR=14 "))


class A20Tests(unittest.TestCase):
    """The A20 scenes in scripts/bench-scenes.sh and the --a20 report (RLT-CNT-004)."""

    def test_the_a20_scenes_load_their_poses_cells(self):
        workdir, args, floor = baselines.scene_spec("a20-bike")
        self.assertEqual(workdir.parts[-2:], ("Fallout New Vegas", "Data"))
        self.assertEqual(args[:7], ["--esm", "FalloutNV.esm", "--wrld", "WastelandNV", "--grid", "-17,0",
                                    "--radius"])
        self.assertEqual(floor, 4500)
        _, args, floor = baselines.scene_spec("a20-interior")
        self.assertEqual(args[:4], ["--esm", "FalloutNV.esm", "--cell", "CraftsmanHomesInterior01"])
        self.assertEqual(floor, 1500)
        self.assertEqual(set(baselines.A20_POSES), {"a20-bike", "a20-interior"})

    def test_only_the_bike_pose_sets_the_hour(self):
        self.assertEqual(baselines.scene_env("a20-bike"), {"BYRO_HOUR": "14"})
        self.assertEqual(baselines.scene_env("a20-interior"), {})
        self.assertEqual(baselines.scene_env("prospector"), {})

    def test_the_report_captures_three_views_and_the_dump_on_both_sides(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        root = Path(scratch.name)
        binary = root / "engine"
        binary.write_text(STUB_ENGINE)
        binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
        out = root / "out"
        head = baselines.Engine(binary, out, "off")
        control = baselines.Engine(binary, out / "control", "off")
        args = baselines.argparse.Namespace(scenes="a20-interior", texture_streaming="off")
        args_log = root / "args.log"
        env = {"STUB_WRITES": "--screenshot --material-dump", "STUB_EXIT": "0",
               "STUB_BODY": "route\tinstances\nlegacy_mask_map\t3\nlegacy_no_signal\t4\n",
               "STUB_ARGS_LOG": str(args_log)}
        with (patch.dict(os.environ, env),
              patch.object(baselines, "scene_spec", return_value=(root, [], 1))):
            self.assertEqual(baselines.a20_report(head, control, args, out), 0)
        for side in ("control", "head"):
            folder = out / "a20" / side
            for view in baselines.A20_VIEWS:
                self.assertTrue((folder / f"a20-interior_{view}.png").is_file())
            self.assertIn("texture_streaming=off", (folder / "manifest.txt").read_text())
        runs = args_log.read_text().splitlines()
        self.assertEqual(len(runs), 6)
        self.assertEqual(sum("--render-debug-mode roughness" in r for r in runs), 2)
        self.assertEqual(sum("--material-dump" in r for r in runs), 2)
        self.assertTrue(all("--camera-pos 1408,7424,-1472" in r for r in runs))
        table = (out / "a20" / "a20.tsv").read_text().splitlines()
        self.assertIn("a20-interior\tcontrol\tlegacy_mask_map\t3\toff", table)
        self.assertIn("a20-interior\thead\tlegacy_no_signal\t4\toff", table)

    def test_a_scene_with_no_a20_pose_is_refused(self):
        args = baselines.argparse.Namespace(scenes="prospector", texture_streaming="off")
        with self.assertRaises(SystemExit) as raised:
            baselines.a20_report(MagicMock(), None, args, Path("/nonexistent"))
        self.assertIn("no pose", str(raised.exception))


if __name__ == "__main__":
    unittest.main()
