#!/usr/bin/env python3
"""Phase 0 prototype of PRD hair-shading's derived inputs, scored against the labelled sample
(Q11, acceptance A10, #7774). Offline and read-only: it changes nothing in the engine.

    python3 scripts/hair-derive-prototype.py            # the table
    python3 scripts/hair-derive-prototype.py --json out.json

Needs `scripts/hair-card-label.py prepare` to have run (the card pictures and geometry under
target/tmp/hair-label/, game data that stays out of the repository) and Pillow and numpy.

Strand direction: the dominant orientation of the structure tensor of the card's picture, inside the
card's own UV footprint with its silhouette edge eroded away, as an axis (0 to 180 degrees). A card passes
when the median over its labelled strokes of the axis error is at most DIRECTION_BAR. Three candidates are
scored: the luminance, the coverage (alpha), and both. Root end: which end of the axis is the tip, from
the way coverage thins ("taper"), from where the picture is darker ("dark"), and from the UV convention
("tip toward +v"); scored where the card's root is labelled. Nothing here takes the game as an input
(HAIR-DER-012); the sample is read per game only to report per game.

Confidence rule (HAIR-DER-006): the median coherence of the per-texel field over every covered texel of the
card, which the engine can compute without knowing where the strands were labelled. The table gives, per
cut-off, how many of the cards kept are right.

Every number is a measurement on 20 cards a game that the designer also saw while writing the rules, so
the numbers say whether a rule is plausible, not that it generalises.
"""

import argparse
import json
import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "target" / "tmp" / "hair-label"
LABELS = ROOT / "docs" / "data" / "hair-cards" / "labels.json"
GAMES = ["fnv", "fo3", "oblivion", "skyrim_se", "fo4"]
SAMPLE = 20
DIRECTION_BAR = 25.0  # PRD Q11, revision 8
DIRECTION_SHARE = 0.80
ROOT_SHARE = 0.90
ERODE = 3  # pixels of silhouette edge left out of the tensor
SMOOTH = 1.2  # Gaussian sigma of the picture before differentiating, pixels
COHERENCE_STEPS = [0.0, 0.05, 0.1, 0.2, 0.3, 0.4, 0.5]
# The per-texel direction (HAIR-DER-002) follows a curving strand, so it is scored where the strokes are:
# the tensor smoothed over a window of this fraction of the picture's longer side, read at each stroke's
# midpoint. Three windows are declared before the run and all are reported.
LOCAL_WINDOWS = [0.05, 0.10, 0.20]
CONFIDENCE_WINDOW = 0.05  # the field the confidence rule reads
CONFIDENCE_CUTS = [0.30, 0.35, 0.40, 0.45]


def gaussian(image, sigma):
    """Separable Gaussian blur, edges replicated."""
    radius = max(1, int(3 * sigma))
    kernel = np.exp(-0.5 * (np.arange(-radius, radius + 1) / sigma) ** 2)
    kernel /= kernel.sum()
    padded = np.pad(image.astype(np.float32), radius, mode="edge")
    rows = np.apply_along_axis(lambda r: np.convolve(r, kernel, mode="valid"), 1, padded)
    return np.apply_along_axis(lambda c: np.convolve(c, kernel, mode="valid"), 0, rows)[:image.shape[0], :image.shape[1]]


def card_mask(card, geometry, size):
    """The card's own triangles, rasterised in the picture's UV frame."""
    u0, v0, u1, v1 = card["view"]
    width, height = size
    uvs, indices = geometry["uvs"], geometry["indices"]
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    for triangle in geometry["triangles"]:
        polygon = [
            ((uvs[indices[3 * triangle + k]][0] - u0) / (u1 - u0) * width,
             (uvs[indices[3 * triangle + k]][1] - v0) / (v1 - v0) * height)
            for k in range(3)
        ]
        draw.polygon(polygon, fill=255)
    return mask


def tensor(gx, gy, weight):
    return np.array([[(weight * gx * gx).sum(), (weight * gx * gy).sum()],
                     [(weight * gx * gy).sum(), (weight * gy * gy).sum()]])


def axis_of(j):
    """Strand axis (degrees, 0 to 180) and coherence (0 to 1) of a gradient tensor."""
    if j.trace() <= 0:
        return None, 0.0
    theta = 0.5 * math.atan2(2 * j[0, 1], j[0, 0] - j[1, 1])  # gradient orientation
    eigen = np.linalg.eigvalsh(j)
    coherence = float((eigen[1] - eigen[0]) / (eigen[1] + eigen[0]))
    return (math.degrees(theta) + 90.0) % 180.0, coherence


def axis_error(a, b):
    d = abs(a - b) % 180.0
    return min(d, 180.0 - d)


def derive(card, geometry, strokes):
    """Everything derived from one card: axes per candidate, root-end votes per cue, the local axis at
    each labelled stroke's midpoint per window."""
    key = card["id"]
    rgba = np.asarray(Image.open(WORK / "img" / f"{key}-rgba.png").convert("RGBA"), np.float32)
    height, width = rgba.shape[:2]
    luma = (0.299 * rgba[..., 0] + 0.587 * rgba[..., 1] + 0.114 * rgba[..., 2]) / 255.0
    alpha = rgba[..., 3] / 255.0
    inside = card_mask(card, geometry, (width, height))
    eroded = np.asarray(inside.filter(ImageFilter.MinFilter(2 * ERODE + 1))) > 0
    if eroded.sum() < 64:
        eroded = np.asarray(inside) > 0

    def gradient(picture):
        smooth = gaussian(picture, SMOOTH)
        gy, gx = np.gradient(smooth)
        return gx, gy

    tensors = {}
    for name, picture in (("luma", luma * alpha), ("alpha", alpha)):
        gx, gy = gradient(picture)
        tensors[name] = tensor(gx, gy, eroded.astype(np.float32))
    both = sum(t / max(t.trace(), 1e-12) for t in tensors.values())
    tensors["both"] = both
    axes = {name: axis_of(j) for name, j in tensors.items()}

    # The per-texel field: the luminance tensor components, smoothed, read at each stroke's midpoint.
    gx, gy = gradient(luma * alpha)
    weight = eroded.astype(np.float32)
    local = {}
    u0, v0, u1, v1 = card["view"]
    for fraction in LOCAL_WINDOWS:
        sigma = fraction * max(width, height)
        jxx, jxy, jyy = (gaussian(weight * c, sigma) for c in (gx * gx, gx * gy, gy * gy))
        found = []
        for stroke in strokes:
            u = (stroke["from"][0] + stroke["to"][0]) / 2
            v = (stroke["from"][1] + stroke["to"][1]) / 2
            x = min(width - 1, max(0, int((u - u0) / (u1 - u0) * width)))
            y = min(height - 1, max(0, int((v - v0) / (v1 - v0) * height)))
            found.append(axis_of(np.array([[jxx[y, x], jxy[y, x]], [jxy[y, x], jyy[y, x]]])))
        local[fraction] = found
        if fraction == CONFIDENCE_WINDOW:
            field = np.sqrt((jxx - jyy) ** 2 + 4 * jxy ** 2) / np.maximum(jxx + jyy, 1e-12)
            covered = eroded & (alpha > 0.5)
            confidence = float(np.median(field[covered if covered.sum() >= 64 else eroded]))

    # Root-end cues along the "both" axis (fall back to the luminance axis).
    axis = axes["both"][0]
    votes = {}
    if axis is not None:
        a = math.radians(axis)
        direction = np.array([math.cos(a), math.sin(a)])
        ys, xs = np.nonzero(np.asarray(inside) > 0)
        t = (xs - width / 2) * direction[0] + (ys - height / 2) * direction[1]
        span = t.max() - t.min()
        if span > 4:
            low = t < t.min() + 0.25 * span
            high = t > t.max() - 0.25 * span
            cov = alpha[ys, xs]
            dark = luma[ys, xs]
            weight = cov > 0.5

            def share(values, where):
                w = weight & where
                return float(values[w].mean()) if w.any() else float("nan")

            # Positive: the tip is toward +direction.
            taper = share(cov, low) - share(cov, high)  # low end thinner: tip is at low end -> negative sign
            votes["taper"] = (-1.0 if taper < 0 else 1.0, abs(taper))
            shade = share(dark, low) - share(dark, high)  # darker end taken as the root
            votes["dark"] = (1.0 if shade < 0 else -1.0, abs(shade))
            votes["uv"] = (1.0 if direction[1] >= 0 else -1.0, 1.0)  # tip toward +v (image rows grow with v)
            # Gravity: a strip's tip hangs lower than its root. The card's vertices are placed along the
            # axis in UV, and their model-space height (the importer's Y-up space) is fitted against it.
            u0, v0, u1, v1 = card["view"]
            corners = sorted({geometry["indices"][3 * tri + k] for tri in geometry["triangles"] for k in range(3)})
            tv = np.array([((geometry["uvs"][i][0] - u0) / (u1 - u0) * width - width / 2) * direction[0]
                           + ((geometry["uvs"][i][1] - v0) / (v1 - v0) * height - height / 2) * direction[1]
                           for i in corners])
            zv = np.array([geometry["positions"][i][1] for i in corners])
            if tv.max() - tv.min() > 4 and zv.max() > zv.min():
                slope = np.polyfit(tv, zv, 1)[0] * (tv.max() - tv.min()) / (zv.max() - zv.min())
                votes["gravity"] = (-1.0 if slope > 0 else 1.0, abs(float(slope)))
    return axes, votes, local, confidence


def sample(labels, cards, game):
    ranked = sorted((c for c in cards if game in c["games"]), key=lambda c: c["games"][game])
    return [c for c in ranked if labels.get(c["id"], {}).get("status") != "unlabelable"][:SAMPLE]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--json")
    args = parser.parse_args()
    cards = json.loads((WORK / "cards.json").read_text())["cards"]
    labels = json.loads(LABELS.read_text())["cards"]
    result = {}
    for game in GAMES:
        rows = []
        for card in sample(labels, cards, game):
            label = labels[card["id"]]
            geometry = json.loads((WORK / "geo" / f"{card['id']}.json").read_text())
            axes, votes, local, confidence = derive(card, geometry, label["strokes"])
            strokes = [s["angle_deg"] for s in label["strokes"]]
            mean = math.degrees(math.atan2(sum(math.sin(math.radians(s)) for s in strokes),
                                           sum(math.cos(math.radians(s)) for s in strokes)))
            row = {"id": card["id"], "texture": card["texture"], "truth_axis": mean % 180.0,
                   "truth_dir": mean, "has_root": label["root"] is not None, "confidence": confidence,
                   "cues": {}}
            for name, (axis, coherence) in axes.items():
                if axis is None:
                    row[name] = {"error": None, "coherence": 0.0}
                    continue
                errors = [axis_error(axis, s % 180.0) for s in strokes]
                row[name] = {"error": float(np.median(errors)), "coherence": coherence, "axis": axis}
            for fraction, found in local.items():
                errors = [axis_error(axis, s % 180.0) for (axis, _), s in zip(found, strokes) if axis is not None]
                coherence = [c for (axis, c) in found if axis is not None]
                row[f"local{fraction:.2f}"] = {"error": float(np.median(errors)) if errors else None,
                                               "coherence": float(np.median(coherence)) if coherence else 0.0}
            axis = row["both"].get("axis")
            for cue, (sign, strength) in votes.items():
                if axis is None:
                    continue
                a = math.radians(axis)
                tip = math.degrees(math.atan2(sign * math.sin(a), sign * math.cos(a)))
                delta = abs((tip - mean + 180.0) % 360.0 - 180.0)
                row["cues"][cue] = {"right": delta <= 90.0, "strength": strength}
            rows.append(row)
        result[game] = rows

    print(f"direction: median axis error per card; pass = at most {DIRECTION_BAR:.0f} deg; "
          f"bar {DIRECTION_SHARE:.0%} of cards")
    print(f"{'game':10} {'candidate':9} {'pass':>9} {'share':>6} {'median':>7}   "
          f"pass share when only cards with coherence >= c are derived (derived/20)")
    for game, rows in result.items():
        for name in ("luma", "alpha", "both", *(f"local{f:.2f}" for f in LOCAL_WINDOWS)):
            ok = [r[name]["error"] is not None and r[name]["error"] <= DIRECTION_BAR for r in rows]
            errors = [r[name]["error"] for r in rows if r[name]["error"] is not None]
            sweep = []
            for c in COHERENCE_STEPS[1:]:
                kept = [r for r in rows if r[name]["coherence"] >= c and r[name]["error"] is not None]
                sweep.append(f"{c:.2f}:{sum(r[name]['error'] <= DIRECTION_BAR for r in kept)}/{len(kept)}")
            print(f"{game:10} {name:9} {sum(ok):>4}/{len(rows):<4} {sum(ok) / len(rows):>5.0%} "
                  f"{np.median(errors):>6.1f}°   {' '.join(sweep)}")
    print(f"\nconfidence rule: per-texel direction (window {CONFIDENCE_WINDOW:.0%}) kept where the median "
          "covered-texel coherence is at least c: right/kept")
    for c in CONFIDENCE_CUTS:
        cells = []
        for game, rows in result.items():
            kept = [r for r in rows if r["confidence"] >= c]
            error = f"local{CONFIDENCE_WINDOW:.2f}"
            cells.append(f"{game} {sum(r[error]['error'] <= DIRECTION_BAR for r in kept)}/{len(kept)}")
        print(f"  c = {c:.2f}   " + "   ".join(cells))
    print(f"\nroot end: share of cards with a labelled root whose tip end is right; bar {ROOT_SHARE:.0%}")
    print(f"{'game':10} {'cue':6} {'right':>9} {'share':>6}")
    for game, rows in result.items():
        rooted = [r for r in rows if r["has_root"]]
        for cue in ("taper", "dark", "uv", "gravity"):
            votes = [r["cues"][cue]["right"] for r in rooted if cue in r["cues"]]
            if votes:
                print(f"{game:10} {cue:6} {sum(votes):>4}/{len(votes):<4} {sum(votes) / len(votes):>5.0%}")
    # Two combinations, declared before they were run: the majority of taper, gravity and uv; and the
    # unanimous case only, the other cards keeping the default (HAIR-DER-006).
    print("\nroot end, combined (taper, gravity, uv): majority over all rooted cards; unanimous over the cards "
          "where all three agree, with how many cards that is")
    print(f"{'game':10} {'majority':>12} {'unanimous':>14}")
    for game, rows in result.items():
        rooted = [r for r in rows if r["has_root"] and all(c in r["cues"] for c in ("taper", "gravity", "uv"))]
        majority = [sum(r["cues"][c]["right"] for c in ("taper", "gravity", "uv")) >= 2 for r in rooted]
        agree = [r for r in rooted if len({r["cues"][c]["right"] for c in ("taper", "gravity", "uv")}) == 1]
        unanimous = [all(r["cues"][c]["right"] for c in ("taper", "gravity", "uv")) for r in agree]
        print(f"{game:10} {sum(majority):>4}/{len(rooted):<3} {sum(majority) / len(rooted):>4.0%} "
              f"{sum(unanimous):>4}/{len(agree):<3} {sum(unanimous) / max(len(agree), 1):>4.0%} "
              f"({len(agree)} of {len(rooted)} derived)")
    if args.json:
        Path(args.json).write_text(json.dumps(result, indent=1))


if __name__ == "__main__":
    main()
