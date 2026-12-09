"""The texture-streaming pin of M-LIGHT content runs (docs/prd/reference-lighting.md
RLT-CNT-004, RLT-CNT-005).

`render.texture_streaming` changes which mip a BA2 texture is drawn at, so a
capture taken with one value cannot be compared with an anchor taken with
another. Every A11, A12 and A13 run pins it in its isolated settings file and
records the value it ran with; A11 refuses a capture whose recorded value
differs from its anchor's.

A directory of captures records the value in `manifest.txt` beside them, as
one `texture_streaming=<value>` line. A capture made by hand is recorded by
writing that line next to it.

The same manifest records each capture's frame window, one
`frames.<capture stem>=<first>-<last>` line: the renderer frames of the run's
`rt-integrity:` lines, which the bench prints from its last counted frame until
exit, so they bracket the capture. The sampling seed is the renderer's frame
counter plus `--rt-test-seed-offset`. A capture held back by pending worker-pool
jobs therefore starts on a later frame and runs other seeds. Two captures of
one seed are comparable only over the same window, and A11 refuses a pair
whose recorded windows differ.
"""

from __future__ import annotations

import re
from pathlib import Path

SETTING_ID = "render.texture_streaming"
CHOICES = ("off", "auto", "on")
# The anchors and baselines taken before 2026-12-07 (#6629) ran with the
# default of the time, which was off.
ANCHOR_VALUE = "off"
MANIFEST = "manifest.txt"
KEY = "texture_streaming"


def settings_toml(value: str) -> str:
    """An isolated settings file that sets only the streaming mode."""
    if value not in CHOICES:
        raise SystemExit(f"{SETTING_ID} must be one of {', '.join(CHOICES)}, not {value!r}")
    return f'version = 1\n\n[settings]\n"{SETTING_ID}" = "{value}"\n'


def recorded(directory: Path, key: str = KEY) -> str | None:
    """The value `directory/manifest.txt` records under `key`, or None when it records none."""
    path = directory / MANIFEST
    if not path.is_file():
        return None
    for line in path.read_text().splitlines():
        name, sep, value = line.partition("=")
        if sep and name.strip() == key:
            return value.strip()
    return None


def record(directory: Path, value: str, key: str = KEY, replace: bool = False) -> None:
    """Record `value` under `key` in `directory/manifest.txt`, keeping its other lines.

    Unless `replace`, refuses when the directory already records another value:
    its captures would then mix two settings under one record. A frame window
    describes one run, so a rerun into the same directory replaces it.
    """
    before = recorded(directory, key)
    if not replace and before is not None and before != value:
        raise SystemExit(f"{directory / MANIFEST} records {key}={before}; this run pins {value}. "
                         "Use another output directory")
    path = directory / MANIFEST
    lines = path.read_text().splitlines() if path.is_file() else []
    lines = [l for l in lines if l.partition("=")[0].strip() != key] + [f"{key}={value}"]
    directory.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n")


def frames_key(capture: Path) -> str:
    """The manifest key of `capture`'s frame window."""
    return f"frames.{capture.stem}"


def frame_window(log_text: str) -> str | None:
    """`<first>-<last>` renderer frame of a bench run's `rt-integrity:` lines, or None."""
    frames = re.findall(r"^rt-integrity: frame=(\d+)", log_text, re.M)
    return f"{frames[0]}-{frames[-1]}" if frames else None
