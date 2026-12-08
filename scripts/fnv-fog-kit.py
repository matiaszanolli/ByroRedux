#!/usr/bin/env python3
"""Original-engine fog capture kit for Fallout: New Vegas (VLM-HF-001, #7428).

  build    write ByroFogKit.esp: nine interior cells that differ in one value each
  analyze  read the nine screenshots and report which fog formula they follow
  selftest run `analyze` on synthetic screenshots and check it finds the formula

Runbook: docs/engine/fnv-fog-capture-kit.md. The plugin holds only cells and
placements of two vanilla statics; it carries no game data.

Needs numpy and Pillow for `analyze` and `selftest`.
"""
import argparse
import math
import pathlib
import re
import struct
import sys
import tempfile

PLUGIN_NAME = "ByroFogKit.esp"
COC_MARKER = 0x00000032  # FalloutNV.esm STAT COCMarkerHeading
TARGET = 0x000B365B  # FalloutNV.esm STAT IndDoorSm01Static: a closed door
TARGET_HALF_WIDTH = 64.0
TARGET_HALF_HEIGHT = 87.5  # pivot at the bottom edge
EYE_Z = 120.0  # approximate eye height over the marker; only the framing depends on it

# Targets, left to right. Distances are out of order so that radial distance and
# view depth predict different curves.
PANEL_AZ = [-28.0, -20.0, -12.0, -4.0, 4.0, 12.0, 20.0, 28.0]
PANEL_DIST = [3250.0, 800.0, 2250.0, 4500.0, 1250.0, 3750.0, 1750.0, 2750.0]
PANEL_HALF_ANGLE = 2.2

# The code row above them: anchor, four bits (8 4 2 1), anchor. It sits nearer
# than every fog near distance, so it also shows an exposure change.
CODE_AZ = [-15.0, -9.0, -3.0, 3.0, 9.0, 15.0]
CODE_DIST = 400.0
CODE_ELEVATION = 11.0
CODE_HALF_ANGLE = 1.2

AMBIENT = 255
NO_FOG = (15000.0, 16000.0, 1.0)  # starts beyond every target
CLIP = 20000.0
# code: (ambient share, near, far, power)
CELLS = {
    0: (1.00, *NO_FOG),
    1: (0.75, *NO_FOG),
    2: (0.50, *NO_FOG),
    3: (0.25, *NO_FOG),
    4: (1.00, 1000.0, 4000.0, 1.0),
    5: (1.00, 1000.0, 4000.0, 0.5),
    6: (1.00, 1000.0, 4000.0, 2.0),
    7: (1.00, 2000.0, 4000.0, 1.0),
    8: (1.00, 1000.0, 6000.0, 1.0),
}
CALIBRATION = [0, 1, 2, 3]
FOG_CELLS = [4, 5, 6, 7, 8]


def cell_name(code):
    return f"FogKit{code:02d}"


# ── plugin ──────────────────────────────────────────────────────────────────

def sub(tag, payload):
    return tag + struct.pack("<H", len(payload)) + payload


def record(tag, form_id, payload, version=15):
    return tag + struct.pack("<IIIIHH", len(payload), 0, form_id, 0, version, 0) + payload


def group(label, kind, payload):
    return b"GRUP" + struct.pack("<I", 24 + len(payload)) + label + struct.pack("<III", kind, 0, 0) + payload


def placement(form_id, base, position, yaw_deg, scale):
    body = sub(b"NAME", struct.pack("<I", base))
    if scale != 1.0:
        body += sub(b"XSCL", struct.pack("<f", scale))
    body += sub(b"DATA", struct.pack("<6f", *position, 0.0, 0.0, math.radians(yaw_deg)))
    return record(b"REFR", form_id, body)


def target(form_id, azimuth, distance, centre_z, half_angle):
    scale = distance * math.tan(math.radians(half_angle)) / TARGET_HALF_WIDTH
    a = math.radians(azimuth)
    position = (distance * math.sin(a), distance * math.cos(a), centre_z - TARGET_HALF_HEIGHT * scale)
    # Yaw by the azimuth, so each door faces the viewpoint.
    return placement(form_id, TARGET, position, azimuth, scale)


def code_slots(code):
    return [0] + [i + 1 for i, bit in enumerate((8, 4, 2, 1)) if code & bit] + [5]


def build_plugin():
    next_id = 0x01000800
    cells = {}  # (block, sub-block) -> bytes
    records = 0
    for code, (share, near, far, power) in CELLS.items():
        cell_id, next_id = next_id, next_id + 1
        level = round(AMBIENT * share)
        lighting = struct.pack(
            "<12B2f2i3f",
            level, level, level, 0,  # ambient
            0, 0, 0, 0,  # directional: off
            0, 0, 0, 0,  # fog colour: black
            near, far, 0, 0, 1.0, CLIP, power,
        )
        cell = record(b"CELL", cell_id, b"".join([
            sub(b"EDID", cell_name(code).encode() + b"\0"),
            sub(b"FULL", f"Fog kit {code}".encode() + b"\0"),
            sub(b"DATA", b"\x01"),  # interior
            sub(b"XCLL", lighting),
            sub(b"LTMP", struct.pack("<I", 0)),  # no lighting template
            sub(b"LNAM", struct.pack("<I", 0)),  # inherit nothing
        ]))
        refs = [placement(next_id, COC_MARKER, (0.0, 0.0, 0.0), 0.0, 1.0)]
        next_id += 1
        for azimuth, distance in zip(PANEL_AZ, PANEL_DIST):
            refs.append(target(next_id, azimuth, distance, EYE_Z, PANEL_HALF_ANGLE))
            next_id += 1
        code_z = EYE_Z + CODE_DIST * math.tan(math.radians(CODE_ELEVATION))
        for slot in code_slots(code):
            refs.append(target(next_id, CODE_AZ[slot], CODE_DIST, code_z, CODE_HALF_ANGLE))
            next_id += 1
        label = struct.pack("<I", cell_id)
        children = group(label, 6, group(label, 9, b"".join(refs)))
        key = (cell_id % 10, cell_id // 10 % 10)
        cells[key] = cells.get(key, b"") + cell + children
        records += 1 + len(refs) + 2  # cell, placements, its two groups

    blocks = b""
    for block in sorted({b for b, _ in cells}):
        subs = b""
        for key in sorted(k for k in cells if k[0] == block):
            subs += group(struct.pack("<I", key[1]), 3, cells[key])
            records += 1
        blocks += group(struct.pack("<I", block), 2, subs)
        records += 1
    top = group(b"CELL", 0, blocks)
    records += 1

    header = record(b"TES4", 0, b"".join([
        sub(b"HEDR", struct.pack("<fiI", 1.34, records, (next_id & 0xFFFFFF))),
        sub(b"CNAM", b"ByroRedux\0"),
        sub(b"MAST", b"FalloutNV.esm\0"),
        sub(b"DATA", struct.pack("<Q", 0)),
    ]), version=2)
    return header + top


def build(args):
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    path = out / PLUGIN_NAME
    path.write_bytes(build_plugin())
    print(f"wrote {path}")
    print("cell        ambient  near   far    power")
    for code, (share, near, far, power) in CELLS.items():
        fog = "no fog" if (near, far, power) == NO_FOG else f"{near:<6.0f} {far:<6.0f} {power}"
        print(f"{cell_name(code)}    {share:>5.0%}    {fog}")


# ── analysis ────────────────────────────────────────────────────────────────

def clamp01(x):
    return min(1.0, max(0.0, x))


def ramp(d, near, far):
    return clamp01((d - near) / (far - near))


# name: fog fraction at distance d. The first is the engine's chosen form.
ENGINE_FORM = "ramp^power (the engine's form)"
FORMS = {
    ENGINE_FORM: lambda d, n, f, p: ramp(d, n, f) ** p,
    "ramp, power ignored": lambda d, n, f, p: ramp(d, n, f),
    "ramp^(1/power)": lambda d, n, f, p: ramp(d, n, f) ** (1.0 / p),
    "1-(1-ramp)^power": lambda d, n, f, p: 1.0 - (1.0 - ramp(d, n, f)) ** p,
    "far read as the range": lambda d, n, f, p: clamp01((d - n) / f) ** p,
    "near ignored": lambda d, n, f, p: clamp01(d / f) ** p,
}


def metrics(focal_px, width):
    """Distance of each target under three readings. `clip` is the length of the
    clip-space x, y, z; the targets are at eye height, so y is zero."""
    out = {"radial distance": [], "view depth": [], "clip-space length": []}
    for az, d in zip(PANEL_AZ, PANEL_DIST):
        a = math.radians(az)
        out["radial distance"].append(d)
        out["view depth"].append(d * math.cos(a))
        out["clip-space length"].append(math.hypot(d * math.sin(a) * focal_px / (width / 2), d * math.cos(a)))
    return out


def blobs(mask, min_area):
    """Connected regions of a boolean image as (pixel index arrays)."""
    import numpy as np

    seen = np.zeros_like(mask)
    height, width = mask.shape
    found = []
    for y0, x0 in zip(*np.nonzero(mask)):
        if seen[y0, x0]:
            continue
        seen[y0, x0] = True
        stack, pixels = [(int(y0), int(x0))], []
        while stack:
            y, x = stack.pop()
            pixels.append((y, x))
            for ny, nx in ((y - 1, x), (y + 1, x), (y, x - 1), (y, x + 1)):
                if 0 <= ny < height and 0 <= nx < width and mask[ny, nx] and not seen[ny, nx]:
                    seen[ny, nx] = True
                    stack.append((ny, nx))
        if len(pixels) >= min_area:
            found.append(np.array(pixels))
    return found


class Shot:
    def __init__(self, path):
        import numpy as np
        from PIL import Image

        self.path = pathlib.Path(path)
        self.lum = np.asarray(Image.open(path).convert("RGB"), dtype=np.float64).mean(axis=2)
        height, width = self.lum.shape
        # Leave out the rows where the HUD draws.
        top, bottom = int(height * 0.12), int(height * 0.70)
        band = self.lum[top:bottom]
        self.black = float(np.median(band))
        found = [b + (top, 0) for b in blobs(band > self.black + 4.0, max(40, width * height // 40000))]
        if not found:
            raise SystemExit(f"{self.path.name}: nothing visible on the black background")
        centres = [b.mean(axis=0) for b in found]
        highest = min(c[0] for c in centres)
        in_code = [c[0] - highest < height * 0.05 for c in centres]
        row = sorted((b for b, c in zip(found, in_code) if c), key=lambda b: b[:, 1].mean())
        self.panels = sorted((b for b, c in zip(found, in_code) if not c), key=lambda b: b[:, 1].mean())
        if len(row) < 2:
            raise SystemExit(f"{self.path.name}: the code row above the targets was not found")
        xs = [b[:, 1].mean() for b in row]
        pitch = (xs[-1] - xs[0]) / 5.0
        slots = {round((x - xs[0]) / pitch) for x in xs}
        if not slots <= set(range(6)) or not {0, 5} <= slots:
            raise SystemExit(f"{self.path.name}: the code row is not where the kit puts it")
        self.code = sum(bit for i, bit in enumerate((8, 4, 2, 1)) if i + 1 in slots)
        if self.code not in CELLS:
            raise SystemExit(f"{self.path.name}: unknown cell code {self.code}")
        self.anchor = row[0]

    def level(self, pixels):
        """Median over the middle of a region found in the reference shot."""
        import numpy as np

        low, high = pixels.min(axis=0), pixels.max(axis=0)
        margin = (high - low) * 0.2
        inner = pixels[np.all((pixels >= low + margin) & (pixels <= high - margin), axis=1)]
        return float(np.median(self.lum[inner[:, 0], inner[:, 1]]))


def natural(path):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", pathlib.Path(path).name.lower())]


def measure(paths):
    import numpy as np

    shots = {}
    for path in sorted(paths, key=natural):
        shot = Shot(path)
        if shot.code in shots:
            print(f"note: {shot.path.name} replaces {shots[shot.code].path.name} for {cell_name(shot.code)}")
        shots[shot.code] = shot
    missing = [cell_name(c) for c in CELLS if c not in shots]
    if missing:
        raise SystemExit("missing captures: " + ", ".join(missing))
    sizes = {s.lum.shape for s in shots.values()}
    if len(sizes) != 1:
        raise SystemExit("the captures have different resolutions")

    reference = shots[0]
    if len(reference.panels) != len(PANEL_AZ):
        raise SystemExit(f"{reference.path.name}: expected {len(PANEL_AZ)} targets, found {len(reference.panels)}")
    for shot in shots.values():
        if np.abs(shot.anchor.mean(axis=0) - reference.anchor.mean(axis=0)).max() > 3.0:
            raise SystemExit(f"{shot.path.name}: the camera moved; take it again without touching the mouse")

    height, width = reference.lum.shape
    tangents = np.array([math.tan(math.radians(a)) for a in PANEL_AZ])
    columns = np.array([p[:, 1].mean() for p in reference.panels])
    focal_px, _centre = np.polyfit(tangents, columns, 1)
    hfov = 2 * math.degrees(math.atan(width / 2 / focal_px))

    # Per target: the displayed level for a known share of the unfogged light.
    # Black fog leaves (1 - fog) of it, so the same table reads the fog back.
    observed = {}
    deviation = 0.0
    tables = []
    for index, pixels in enumerate(reference.panels):
        shares = [0.0] + [CELLS[c][0] for c in reversed(CALIBRATION)]
        levels = [reference.black] + [shots[c].level(pixels) for c in reversed(CALIBRATION)]
        if any(b <= a for a, b in zip(levels, levels[1:])):
            raise SystemExit(
                f"target {index + 1}: brightness does not rise with the cell's ambient light "
                f"({', '.join(f'{v:.0f}' for v in levels)}); the display cannot be calibrated"
            )
        tables.append((levels, shares))
        full = levels[-1] - levels[0]
        deviation = max(deviation, max(abs((v - levels[0]) / full - s) for v, s in zip(levels, shares)))
    for code in FOG_CELLS:
        observed[code] = [
            1.0 - float(np.interp(shots[code].level(p), *tables[i])) for i, p in enumerate(reference.panels)
        ]

    anchor = reference.level(reference.anchor)
    drift = max(abs(shots[c].level(reference.anchor) / anchor - 1.0) for c in FOG_CELLS)

    scores = []
    distances = metrics(focal_px, width)
    for metric, ds in distances.items():
        for form, fog in FORMS.items():
            errors = [
                observed[code][i] - fog(d, *CELLS[code][1:]) for code in FOG_CELLS for i, d in enumerate(ds)
            ]
            scores.append((math.sqrt(sum(e * e for e in errors) / len(errors)), form, metric))
    scores.sort()
    return {
        "observed": observed,
        "distances": distances,
        "scores": scores,
        "hfov": hfov,
        "deviation": deviation,
        "drift": drift,
        "size": (width, height),
    }


def verdict(result):
    best_rms, best_form, best_metric = result["scores"][0]
    rival = next(rms for rms, form, _ in result["scores"] if form != best_form)
    if result["drift"] > 0.05:
        return "inconclusive", "the exposure changed between captures (see the runbook)"
    if best_rms > 0.05:
        return "none", "no tested formula fits the captures"
    if rival < 2 * best_rms or rival - best_rms < 0.02:
        return "inconclusive", "two formulas fit about equally well"
    return best_form, best_metric


def report(result):
    width, height = result["size"]
    print(f"{width}x{height}, horizontal FOV from the targets: {result['hfov']:.1f} degrees")
    print(f"display response, largest departure from linear: {result['deviation']:.1%} (calibrated out)")
    print(f"exposure change on the unfogged code row: {result['drift']:.1%}")
    print("\nbest fits (root-mean-square error of the fog fraction):")
    for rms, form, metric in result["scores"][:6]:
        print(f"  {rms:.3f}  {form:32} over {metric}")
    _, form, metric = result["scores"][0]
    print(f"\nmeasured fog against {form} over {metric}:")
    order = sorted(range(len(PANEL_DIST)), key=lambda i: PANEL_DIST[i])
    print("  cell      near   far  power  " + "".join(f"{PANEL_DIST[i]:>11.0f}" for i in order))
    for code in FOG_CELLS:
        _, near, far, power = CELLS[code]
        cells = "".join(
            f"  {result['observed'][code][i]:.2f}/{FORMS[form](result['distances'][metric][i], near, far, power):.2f}"
            for i in order
        )
        print(f"  {cell_name(code)} {near:>5.0f} {far:>5.0f}  {power:<5}{cells}")
    what, why = verdict(result)
    if what == ENGINE_FORM:
        print(f"\nVERDICT: the original follows the engine's form, measured over {why}.")
    elif what in FORMS:
        print(f"\nVERDICT: the original follows '{what}' over {why}, NOT the engine's form.")
    else:
        print(f"\nVERDICT: {what}: {why}.")


def analyze(args):
    paths = []
    for item in args.shots:
        item = pathlib.Path(item)
        if item.is_dir():
            paths += [p for p in item.iterdir() if p.suffix.lower() in (".bmp", ".png", ".jpg", ".jpeg", ".tga")]
        else:
            paths.append(item)
    report(measure(paths))


# ── self-test ───────────────────────────────────────────────────────────────

def synthetic(folder, form, metric, width=1920, height=1080, hfov=75.0):
    """Draw the nine captures as an original engine following `form` over
    `metric` would, through a non-linear display curve."""
    import numpy as np
    from PIL import Image

    focal = width / 2 / math.tan(math.radians(hfov / 2))
    distances = metrics(focal, width)[metric]
    albedo = 0.42

    def draw(image, azimuth, elevation, half_angle, light):
        x = width / 2 + focal * math.tan(math.radians(azimuth))
        y = height / 2 - focal * math.tan(math.radians(elevation))
        half_w = focal * math.tan(math.radians(half_angle))
        half_h = half_w * TARGET_HALF_HEIGHT / TARGET_HALF_WIDTH
        value = round(255 * (albedo * light) ** 0.8)
        image[int(y - half_h):int(y + half_h), int(x - half_w):int(x + half_w)] = value

    for code, (share, near, far, power) in CELLS.items():
        image = np.zeros((height, width), dtype=np.uint8)
        for i, azimuth in enumerate(PANEL_AZ):
            fog = FORMS[form](distances[i], near, far, power)
            draw(image, azimuth, 0.0, PANEL_HALF_ANGLE, share * (1.0 - fog))
        for slot in code_slots(code):
            draw(image, CODE_AZ[slot], CODE_ELEVATION, CODE_HALF_ANGLE, share)
        Image.fromarray(image).convert("RGB").save(folder / f"ScreenShot{code}.png")


def selftest(_args):
    cases = [
        (ENGINE_FORM, "radial distance"),
        (ENGINE_FORM, "clip-space length"),
        ("1-(1-ramp)^power", "view depth"),
        ("far read as the range", "radial distance"),
    ]
    for form, metric in cases:
        with tempfile.TemporaryDirectory() as tmp:
            folder = pathlib.Path(tmp)
            synthetic(folder, form, metric)
            got = verdict(measure(list(folder.iterdir())))
        if got != (form, metric):
            raise SystemExit(f"FAIL: drew '{form}' over {metric}, analysis said {got}")
        print(f"ok: recovered '{form}' over {metric}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("build", help="write the capture plugin")
    p.add_argument("--out", default="target/fnv-fog-kit", help="output folder (default: %(default)s)")
    p.set_defaults(run=build)
    p = commands.add_parser("analyze", help="report which formula the captures follow")
    p.add_argument("shots", nargs="+", help="the screenshots, or a folder holding only them")
    p.set_defaults(run=analyze)
    p = commands.add_parser("selftest", help="check the analysis on synthetic captures")
    p.set_defaults(run=selftest)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    sys.exit(main())
