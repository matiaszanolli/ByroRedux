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
"""

from __future__ import annotations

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


def recorded(directory: Path) -> str | None:
    """The value `directory/manifest.txt` records, or None when it records none."""
    path = directory / MANIFEST
    if not path.is_file():
        return None
    for line in path.read_text().splitlines():
        key, sep, value = line.partition("=")
        if sep and key.strip() == KEY:
            return value.strip()
    return None


def record(directory: Path, value: str) -> None:
    """Record `value` in `directory/manifest.txt`, keeping its other lines.

    Refuses when the directory already records another value: its captures
    would then mix two settings under one record.
    """
    before = recorded(directory)
    if before is not None and before != value:
        raise SystemExit(f"{directory / MANIFEST} records {KEY}={before}; this run pins {value}. "
                         "Use another output directory")
    path = directory / MANIFEST
    lines = path.read_text().splitlines() if path.is_file() else []
    lines = [l for l in lines if l.partition("=")[0].strip() != KEY] + [f"{KEY}={value}"]
    directory.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n")
