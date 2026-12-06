#!/usr/bin/env python3
"""Phase 0 prototype of PRD hair-shading's strand variation input (HAIR-DER-004, §3.4; #7774).
Offline and read-only: it changes nothing in the engine.

    python3 scripts/hair-strand-variation-prototype.py            # the table
    python3 scripts/hair-strand-variation-prototype.py --json out.json

Needs `scripts/hair-card-label.py prepare` to have run (the card pictures and geometry under
target/tmp/hair-label/, game data that stays out of the repository) and Pillow, numpy, scipy.

The candidate (PRD §3.4: "separation of neighbouring strands in the card texture"): the value at a
texel is the card picture's luminance, smoothed *along the strand* and not across it. Along the strand
the value is an average over the strand's own length, so it is constant where the strand is; across it
nothing is averaged, so neighbouring strands keep their different values. The strand direction is the
per-texel field of `hair-derive-prototype.py` (the structure tensor of the picture, smoothed over a
window), which Q11 already scores; the value is then stretched to 0..1 between the 2nd and 98th
percentile inside the card's own triangles.

What can be scored. The labels hold strokes along strands: they give the strand's direction at a place,
not the path of one strand (a hand-drawn straight stroke leaves a strand a pixel or two wide). So
HAIR-DER-004's "constant along a strand" is scored as anisotropy at the strokes: from points on a stroke,
how far the value moves a short lag along the stroke, against how far it moves the same lag across it.
A value that is constant along strands and differs between them moves much less along than across.
The other half of the definition, whether the values belong to separate strands, has no labels. The
confidence rule of HAIR-DER-006 keeps `default` (zero) for a card whose value spreads too little to be a
variation. Controls, declared with the candidate: the unsmoothed picture (what the direction of the
strands alone gives); the same smoothing turned a right angle (which must do worse than the picture); and
smoothing along each stroke's own labelled direction in place of the derived one (which separates a wrong
direction from a wrong candidate). Every number is a measurement on the 20 cards a game that the designer
also saw while writing the rule, so the numbers say whether the rule is plausible, not that it generalises.
"""

import argparse
import importlib.util
import json
import math
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import map_coordinates

ROOT = Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("derive", ROOT / "scripts" / "hair-derive-prototype.py")
derive = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(derive)

WORK, LABELS, GAMES = derive.WORK, derive.LABELS, derive.GAMES
ALONG = [0.05, 0.10, 0.20]  # Gaussian sigma along the strand, as a share of the picture's longer side
FIELD = 0.10  # window of the direction field (derive.LOCAL_WINDOWS)
LAGS = [0.01, 0.02, 0.04]  # step along or across, as a share of the picture's longer side
CONTRAST = [0.05, 0.10, 0.20]  # a card carries variation when the value's raw 2-98 percentile spread is at least this
STROKE_SAMPLES = 24
INNER = 0.10  # stroke ends left out
TAPS = 3  # sigmas of the line average on each side
LINE_STEPS = 24  # taps of the line average
FIELD_POINTS = 4000  # pixels of the card that set the percentile stretch


def direction_field(luma_alpha, eroded, sigma):
    """Per-texel strand axis (radians) and coherence: the structure tensor of the picture, smoothed."""
    gy, gx = np.gradient(derive.gaussian(luma_alpha, derive.SMOOTH))  # rows first
    weight = eroded.astype(np.float32)
    jxx, jxy, jyy = (derive.gaussian(weight * c, sigma) for c in (gx * gx, gx * gy, gy * gy))
    theta = 0.5 * np.arctan2(2 * jxy, jxx - jyy) + math.pi / 2  # perpendicular to the gradient
    trace = jxx + jyy
    coherence = np.sqrt((jxx - jyy) ** 2 + 4 * jxy ** 2) / np.maximum(trace, 1e-12)
    return theta, coherence


def value_at(picture, xs, ys, theta, sigma):
    """The candidate at points: the Gaussian line average of `picture` through each point along its
    direction `theta` (radians, per point). `sigma` None reads the picture itself."""
    if sigma is None:
        return map_coordinates(picture, [ys, xs], order=1, mode="nearest")
    offsets = np.linspace(-TAPS * sigma, TAPS * sigma, 2 * LINE_STEPS + 1)
    weights = np.exp(-0.5 * (offsets / sigma) ** 2)
    shifts_x = xs[..., None] + offsets * np.cos(theta)[..., None]
    shifts_y = ys[..., None] + offsets * np.sin(theta)[..., None]
    values = map_coordinates(picture, [shifts_y, shifts_x], order=1, mode="nearest")
    return (values * weights).sum(axis=-1) / weights.sum()


def stroke_points(stroke, card, size):
    """Points on the stroke's inner part, in picture pixels, and its unit direction."""
    u0, v0, u1, v1 = card["view"]
    width, height = size
    ax = (stroke["from"][0] - u0) / (u1 - u0) * width
    ay = (stroke["from"][1] - v0) / (v1 - v0) * height
    bx = (stroke["to"][0] - u0) / (u1 - u0) * width
    by = (stroke["to"][1] - v0) / (v1 - v0) * height
    length = math.hypot(bx - ax, by - ay)
    if length < 4:
        return None
    f = np.linspace(INNER, 1.0 - INNER, STROKE_SAMPLES)
    return ax + (bx - ax) * f, ay + (by - ay) * f, math.atan2(by - ay, bx - ax)


def card_scores(card, geometry, strokes):
    key = card["id"]
    rgba = np.asarray(Image.open(WORK / "img" / f"{key}-rgba.png").convert("RGBA"), np.float32)
    height, width = rgba.shape[:2]
    luma = (0.299 * rgba[..., 0] + 0.587 * rgba[..., 1] + 0.114 * rgba[..., 2]) / 255.0
    alpha = rgba[..., 3] / 255.0
    inside = derive.card_mask(card, geometry, (width, height))
    eroded = np.asarray(inside.filter(derive.ImageFilter.MinFilter(2 * derive.ERODE + 1))) > 0
    if eroded.sum() < 64:
        eroded = np.asarray(inside) > 0
    picture = (luma * alpha).astype(np.float32)
    longer = max(width, height)
    theta, _ = direction_field(picture, eroded, FIELD * longer)

    def field_theta(xs, ys):
        column = np.clip(xs.astype(int), 0, width - 1)
        row = np.clip(ys.astype(int), 0, height - 1)
        return theta[row, column]

    ys_all, xs_all = np.nonzero(eroded)
    pick = np.linspace(0, len(xs_all) - 1, min(len(xs_all), FIELD_POINTS)).astype(int)
    fx, fy = xs_all[pick].astype(np.float32), ys_all[pick].astype(np.float32)
    found = [p for p in (stroke_points(s, card, (width, height)) for s in strokes) if p]

    variants = [("picture", None)]
    variants += [(name, share) for share in ALONG for name in ("derived", "labelled", "across")]
    out = {"id": key, "variants": {}}
    for name, share in variants:
        sigma = None if share is None else share * longer
        turn = math.pi / 2 if name == "across" else 0.0
        # The stretch is the derived field's own (`labelled` has no field; it borrows the derived one).
        whole = value_at(picture, fx, fy, field_theta(fx, fy) + turn, sigma)
        low, high = np.percentile(whole, [2, 98])
        span = max(high - low, 1e-6)

        def value(xs, ys, angle):
            along = np.full(xs.shape, angle) if name == "labelled" else field_theta(xs, ys) + turn
            return np.clip((value_at(picture, xs, ys, along, sigma) - low) / span, 0.0, 1.0)

        moves = {f"{lag:.2f}": [] for lag in LAGS}
        for xs, ys, angle in found:
            here = value(xs, ys, angle)
            for lag in LAGS:
                step = lag * longer
                along = value(xs + step * math.cos(angle), ys + step * math.sin(angle), angle)
                across = value(xs - step * math.sin(angle), ys + step * math.cos(angle), angle)
                moves[f"{lag:.2f}"].append((float(np.abs(along - here).mean()),
                                            float(np.abs(across - here).mean())))
        label = name if share is None else f"{name}@{share:.2f}"
        out["variants"][label] = {"moves": moves, "spread": float(high - low)}
    return out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--json")
    args = parser.parse_args()
    cards = json.loads((WORK / "cards.json").read_text())["cards"]
    labels = json.loads(LABELS.read_text())["cards"]
    result = {}
    for game in GAMES:
        rows = []
        for card in derive.sample(labels, cards, game):
            geometry = json.loads((WORK / "geo" / f"{card['id']}.json").read_text())
            rows.append(card_scores(card, geometry, labels[card["id"]]["strokes"]))
        result[game] = rows

    print("strand variation at the labelled strokes. Per lag (share of the picture): the mean change of the "
          "value (0..1) along / across the stroke, and the share of strokes where along < across")
    print(f"{'game':10} {'variant':14} " + " ".join(f"{'lag ' + format(lag, '.2f'):>22}" for lag in LAGS)
          + "   cards derived at contrast " + " ".join(f"{c:.2f}" for c in CONTRAST))
    for game, rows in result.items():
        for variant in rows[0]["variants"]:
            cells = []
            for lag in LAGS:
                pairs = np.array([p for row in rows for p in row["variants"][variant]["moves"][f"{lag:.2f}"]])
                cells.append(f"{pairs[:, 0].mean():.3f}/{pairs[:, 1].mean():.3f} "
                             f"{np.mean(pairs[:, 0] < pairs[:, 1]):>4.0%}")
            spreads = [row["variants"][variant]["spread"] for row in rows]
            derived = " ".join(f"{sum(v >= c for v in spreads):>2}/{len(spreads):<2}" for c in CONTRAST)
            print(f"{game:10} {variant:14} " + " ".join(f"{c:>22}" for c in cells) + f"   {derived}")
    if args.json:
        Path(args.json).write_text(json.dumps(result, indent=1))


if __name__ == "__main__":
    main()
