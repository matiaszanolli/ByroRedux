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
# it was given to STUB_SETTINGS_COPY when set, then exits STUB_EXIT.
STUB_ENGINE = """#!/usr/bin/env bash
echo "bench: entities=5 wall_ms=1.0"
if [[ -n "${STUB_SETTINGS_COPY:-}" ]]; then cp "$BYROREDUX_SETTINGS_PATH" "$STUB_SETTINGS_COPY"; fi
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


if __name__ == "__main__":
    unittest.main()
