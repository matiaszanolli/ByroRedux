#!/usr/bin/env python3
"""Does vertex colour carry the strand's root-to-tip order, or the card's layer depth? (A10, PRD §3.4)

Scores each vertex-colour channel against the owner's labels, on the same sample the derivation
prototype uses (`hair-derive-prototype.py`: the first 20 labelled hair cards per game).

Root to tip: a card's vertices are projected on the labelled strand direction in UV (the mean of the
owner's strokes, root toward tip). A channel "trends" on a card when it varies by more than 0.02 across the
card's vertices and its Pearson correlation with that projection is at least TREND in size. The rule
under test is a fixed sign per game and channel ("the value rises toward the tip" or "falls toward it").
It is right on a card when the trend has that sign. The Q11 bar for the root end is ROOT_SHARE.

Layer depth: the labels say nothing about it, so it cannot be scored. What is measured is whether a
channel follows a geometric proxy of depth: the vertex's distance from its shape's centroid in the
horizontal plane (outer vertices are further out). A channel that tracks it would be a candidate; one
that does not has nothing to offer HAIR-SHD-004. This is a correlation, not a score.

Needs `target/tmp/hair-label/` from `hair-card-label.py prepare` (colours came with the 2026-12-06 export).
"""
import importlib.util
import json
import math
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("derive", HERE / "hair-derive-prototype.py")
assert spec and spec.loader
derive = importlib.util.module_from_spec(spec)
spec.loader.exec_module(derive)

VARIES = 0.02
TREND = 0.5  # |Pearson r| a channel must reach on a card to count as a trend
CHANNELS = "rgba"


def pearson(a, b):
    if a.std() < 1e-9 or b.std() < 1e-9:
        return 0.0
    return float(np.corrcoef(a, b)[0, 1])


def main():
    cards = json.loads((derive.WORK / "cards.json").read_text())["cards"]
    labels = json.loads(derive.LABELS.read_text())["cards"]
    print(f"root to tip: cards where a channel trends (|r| >= {TREND}) along the strand; "
          f"'up' = the value rises toward the tip; bar {derive.ROOT_SHARE:.0%}")
    print(f"{'game':10} {'ch':2} {'varies':>6} {'trend':>6} {'up':>4} {'down':>5} {'best rule':>10}")
    depth = []
    for game in derive.GAMES:
        tally = {c: [0, 0, 0, 0] for c in CHANNELS}  # varies, trends, up, down
        depth_r = {c: [] for c in CHANNELS}
        n = 0
        for card in derive.sample(labels, cards, game):
            label = labels[card["id"]]
            geo = json.loads((derive.WORK / "geo" / f"{card['id']}.json").read_text())
            colors = np.asarray(geo.get("colors") or [], np.float32)
            strokes = [s["angle_deg"] for s in label["strokes"]]
            if not strokes or len(colors) != len(geo["positions"]):
                continue
            n += 1
            mean = math.atan2(sum(math.sin(math.radians(s)) for s in strokes),
                              sum(math.cos(math.radians(s)) for s in strokes))
            direction = np.array([math.cos(mean), math.sin(mean)])
            corners = sorted({geo["indices"][3 * t + k] for t in geo["triangles"] for k in range(3)})
            t = np.array([np.dot(geo["uvs"][i], direction) for i in corners])
            pos = np.asarray(geo["positions"], np.float32)
            radius = np.hypot(pos[:, 0] - pos[:, 0].mean(), pos[:, 2] - pos[:, 2].mean())
            for c, name in enumerate(CHANNELS):
                values = colors[corners, c]
                if values.max() - values.min() > VARIES:
                    tally[name][0] += 1
                    r = pearson(values, t)
                    if abs(r) >= TREND:
                        tally[name][1] += 1
                        tally[name][2 if r > 0 else 3] += 1
                whole = colors[:, c]
                if whole.max() - whole.min() > VARIES:
                    depth_r[name].append(pearson(whole, radius))
        for name in CHANNELS:
            varies, trends, up, down = tally[name]
            best = max(up, down)
            rule = f"{'up' if up >= down else 'down'} {best}/{n}" if trends else "-"
            print(f"{game:10} {name:2} {varies:>6} {trends:>6} {up:>4} {down:>5} {rule:>10}")
            if depth_r[name]:
                depth.append((game, name, len(depth_r[name]), float(np.median(depth_r[name]))))
    print("\nlayer depth proxy: median Pearson r of a varying channel with the vertex's horizontal distance "
          "from its shape's centroid")
    print(f"{'game':10} {'ch':2} {'shapes':>6} {'median r':>9}")
    for game, name, count, r in depth:
        print(f"{game:10} {name:2} {count:>6} {r:>+9.2f}")


if __name__ == "__main__":
    main()
