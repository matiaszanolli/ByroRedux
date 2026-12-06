#!/usr/bin/env python3
"""Label the hair-card sample of PRD hair-shading (Q11, acceptance A10, #7774).

1. Export the sample's geometry and textures, once per game, into
   target/tmp/hair-label/export/<game>/:
       cargo run --release -p byroredux --example hair_input_census -- \\
           ... --export target/tmp/hair-label/export/<game> --textures <archive>...
2. python3 scripts/hair-card-label.py prepare
3. python3 scripts/hair-card-label.py serve      # then open the printed address

The held-out set (PRD hair-shading Q11, rev 9) is the next SAMPLE hair cards per game after
the first sample, in rank order, skipping cards already labelled in the first sample under
another game. Export with the census's full reserve, `prepare`, then
`serve --set held_out`: its labels carry `"set": "held_out"`; the first sample's carry none.

Everything under target/tmp/hair-label/ is game data and stays out of the repository.
The labels, coordinates and angles keyed by asset path, are written to
docs/data/hair-cards/labels.json as they are saved. Needs Pillow and numpy.
"""

import argparse
import hashlib
import io
import json
import math
import os
import re
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "target" / "tmp" / "hair-label"
LABELS = ROOT / "docs" / "data" / "hair-cards" / "labels.json"
PAGE = Path(__file__).with_suffix(".html")
GAMES = ["fnv", "fo3", "oblivion", "skyrim_se", "fo4"]
SAMPLE = 20  # Must match `hair_input_census`.
FIRST = "first"
MIN_STROKES = 3
# Mean difference (0-255) up to which two games' textures are the same picture.
SAME_PICTURE = 2.0
MISSING = "texture not in the game archives"
ANGLE_NOTE = (
    "angle_deg is measured in texture pixels from +u toward +v, along the stroke "
    "from root to tip. Where root is null the stroke's sense is not meaningful."
)


def view_of(rect):
    """The UV region a card's picture covers, with a margin."""
    u0, v0, u1, v1 = rect
    margin = 0.06 * max(u1 - u0, v1 - v0)
    return [u0 - margin, v0 - margin, u1 + margin, v1 + margin]


def same_picture(a, b):
    """Games ship one painting compressed separately, so bytes are no test."""
    import numpy as np
    from PIL import Image

    if a is None or b is None:
        return a is None and b is None
    x, y = (Image.open(p).convert("RGBA") for p in (a, b))
    if x.size != y.size:
        return False
    difference = np.asarray(x, np.int16) - np.asarray(y, np.int16)
    return float(np.abs(difference).mean()) <= SAME_PICTURE


def render(dds_path, view, out_prefix):
    """Cut the view out of the (repeating) texture and write the three pictures."""
    import numpy as np
    from PIL import Image

    texture = np.asarray(Image.open(dds_path).convert("RGBA"))
    height, width = texture.shape[:2]
    u0, v0, u1, v1 = view
    native_w, native_h = (u1 - u0) * width, (v1 - v0) * height
    scale = min(1000.0 / max(native_w, native_h), 8.0)
    out_w, out_h = max(1, round(native_w * scale)), max(1, round(native_h * scale))
    # Twice the output size, then filtered down, so a tiling card does not alias.
    us = u0 + (np.arange(out_w * 2) + 0.5) / (out_w * 2) * (u1 - u0)
    vs = v0 + (np.arange(out_h * 2) + 0.5) / (out_h * 2) * (v1 - v0)
    columns = np.floor(us * width).astype(np.int64) % width
    rows = np.floor(vs * height).astype(np.int64) % height
    picture = Image.fromarray(texture[rows[:, None], columns[None, :]])
    channels = [c.resize((out_w, out_h), Image.Resampling.BOX) for c in picture.split()]
    Image.merge("RGBA", channels).save(f"{out_prefix}-rgba.png")
    Image.merge("RGB", channels[:3]).save(f"{out_prefix}-rgb.png")
    channels[3].save(f"{out_prefix}-alpha.png")
    # Starting brightness for the page: hair paintings are often very dark.
    colour = np.asarray(Image.merge("RGB", channels[:3]), np.float32).mean(axis=-1)
    covered = colour[np.asarray(channels[3]) > 64]
    bright = float(np.percentile(covered if covered.size else colour, 98))
    return [width, height], round(min(4.0, max(1.0, 220.0 / max(bright, 1.0))), 1)


def prepare(_args):
    export = WORK / "export"
    images, geometry = WORK / "img", WORK / "geo"
    images.mkdir(parents=True, exist_ok=True)
    geometry.mkdir(parents=True, exist_ok=True)
    cards = {}
    seen = {}  # (texture, strip UVs) -> [(card id, texture file)]
    for game in GAMES:
        listing = export / game / "export.json"
        if not listing.exists():
            sys.exit(f"{listing} is missing: run the export for {game} first")
        for card in json.loads(listing.read_text()):
            dds = export / game / card["dds"] if card["dds"] else None
            indices, uvs = card["indices"], card["uvs"]
            corners = [indices[3 * t + k] for t in card["triangles"] for k in range(3)]
            # One card across games when the path, the strip's UVs and the picture agree.
            identity = json.dumps(
                [card["texture"], sorted([round(x, 4) for x in uvs[i]] for i in corners)]
            )
            variants = seen.setdefault(identity, [])
            key = next((k for k, other in variants if same_picture(dds, other)), None)
            if key:
                cards[key]["games"][game] = card["rank"]
                continue
            key = hashlib.sha1(f"{identity}#{len(variants)}".encode()).hexdigest()[:12]
            variants.append((key, dds))
            view = view_of(card["rect"])
            size, gain = render(dds, view, images / key) if dds else (None, 1.0)
            cards[key] = {
                "id": key,
                "games": {game: card["rank"]},
                **{k: card[k] for k in ("texture", "model", "shape", "island", "rect")},
                "view": view,
                "texture_size": size,
                "gain": gain,
            }
            (geometry / f"{key}.json").write_text(
                json.dumps(
                    {
                        "positions": card["positions"],
                        "uvs": uvs,
                        "colors": card.get("colors", []),
                        "indices": indices,
                        "triangles": card["triangles"],
                    }
                )
            )
    ordered = sorted(
        cards.values(),
        key=lambda c: min((rank, GAMES.index(g)) for g, rank in c["games"].items()),
    )
    (WORK / "cards.json").write_text(json.dumps({"sample": SAMPLE, "cards": ordered}))
    missing = sum(c["texture_size"] is None for c in ordered)
    print(f"{len(ordered)} cards prepared, {missing} without a texture")


def load_labels(path):
    if path.exists():
        return json.loads(path.read_text())
    return {"version": 1, "angle": ANGLE_NOTE, "cards": {}}


def save_labels(path, labels):
    path.parent.mkdir(parents=True, exist_ok=True)
    scratch = path.with_suffix(".json.tmp")
    scratch.write_text(json.dumps(labels, indent=1, sort_keys=True) + "\n")
    os.replace(scratch, path)


def entry(card, status, reason=None, root=None, strokes=()):
    keep = ("games", "texture", "model", "shape", "island", "rect", "texture_size")
    return {
        **{k: card[k] for k in keep},
        "status": status,
        "reason": reason,
        "root": root,
        "strokes": list(strokes),
    }


def point(value, view):
    """A UV pair inside the card's picture, or ValueError."""
    if not (isinstance(value, list) and len(value) == 2):
        raise ValueError("a point is [u, v]")
    u, v = (float(x) for x in value)
    if not (view[0] <= u <= view[2] and view[1] <= v <= view[3]):
        raise ValueError("a point lies outside the card")
    return [round(u, 5), round(v, 5)]


def checked(card, body):
    """The label entry for one submission from the page."""
    status = body.get("status")
    if status == "unlabelable":
        reason = str(body.get("reason") or "")[:80]
        if not reason:
            raise ValueError("an unlabelable card needs a reason")
        return entry(card, status, reason=reason)
    if status != "labelled" or card["texture_size"] is None:
        raise ValueError("unknown status")
    width, height = card["texture_size"]
    strokes = []
    for stroke in body.get("strokes") or []:
        start = point(stroke.get("from"), card["view"])
        end = point(stroke.get("to"), card["view"])
        dx, dy = (end[0] - start[0]) * width, (end[1] - start[1]) * height
        if dx == 0 and dy == 0:
            raise ValueError("a stroke has no length")
        angle = round(math.degrees(math.atan2(dy, dx)), 2)
        strokes.append({"from": start, "to": end, "angle_deg": angle})
    if len(strokes) < MIN_STROKES:
        raise ValueError(f"draw at least {MIN_STROKES} arrows")
    root = body.get("root")
    root = None if root is None else point(root, card["view"])
    return entry(card, status, root=root, strokes=strokes)


def serve(args):
    listing = WORK / "cards.json"
    if not listing.exists():
        sys.exit("run `prepare` first")
    cards = {c["id"]: c for c in json.loads(listing.read_text())["cards"]}
    labels_path = Path(args.labels)
    labels = load_labels(labels_path)
    # A card with no texture cannot be labelled; the next reserve rank replaces it.
    for key, card in cards.items():
        if card["texture_size"] is None and key not in labels["cards"]:
            labels["cards"][key] = entry(card, "unlabelable", reason=MISSING)
    save_labels(labels_path, labels)
    hosts = {f"127.0.0.1:{args.port}", f"localhost:{args.port}"}

    class Handler(BaseHTTPRequestHandler):
        def reply(self, code, kind, data):
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.headers.get("Host") not in hosts:
                return self.reply(403, "text/plain", b"wrong host")
            path = self.path.split("?")[0]
            if path == "/":
                return self.reply(200, "text/html; charset=utf-8", PAGE.read_bytes())
            if path == "/cards.json":
                data = json.dumps({**json.loads(listing.read_bytes()), "set": args.set})
                return self.reply(200, "application/json", data.encode())
            if path == "/labels":
                data = json.dumps(labels["cards"]).encode()
                return self.reply(200, "application/json", data)
            if re.fullmatch(r"/img/[0-9a-f]{12}-(rgba|rgb|alpha)\.png", path):
                file, kind = WORK / path[1:], "image/png"
            elif re.fullmatch(r"/geo/[0-9a-f]{12}\.json", path):
                file, kind = WORK / path[1:], "application/json"
            else:
                return self.reply(404, "text/plain", b"not found")
            if not file.exists():
                return self.reply(404, "text/plain", b"not found")
            return self.reply(200, kind, file.read_bytes())

        def do_POST(self):
            origin = self.headers.get("Origin")
            kind = self.headers.get("Content-Type", "")
            # Another site's page can neither pass this origin nor send JSON unasked.
            if (
                self.headers.get("Host") not in hosts
                or (origin and origin.removeprefix("http://") not in hosts)
                or not kind.startswith("application/json")
                or self.path != "/label"
            ):
                return self.reply(403, "text/plain", b"refused")
            try:
                length = int(self.headers.get("Content-Length", 0))
                if not 0 < length <= 65536:
                    raise ValueError("bad length")
                body = json.load(io.BytesIO(self.rfile.read(length)))
                card = cards[body["id"]]
                labels["cards"][card["id"]] = {
                    **checked(card, body),
                    **({} if args.set == FIRST else {"set": args.set}),
                }
            except (ValueError, KeyError, TypeError, AttributeError) as error:
                return self.reply(400, "text/plain", str(error).encode())
            save_labels(labels_path, labels)
            data = json.dumps(labels["cards"][card["id"]]).encode()
            return self.reply(200, "application/json", data)

        def log_message(self, format, *args):
            pass

    print(f"http://127.0.0.1:{args.port}/  (labels: {labels_path}; Ctrl-C stops)", flush=True)
    HTTPServer(("127.0.0.1", args.port), Handler).serve_forever()


def main():
    parser = argparse.ArgumentParser(description="Label the hair-card sample.")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("prepare", help="render the exported cards")
    server = commands.add_parser("serve", help="serve the labelling page on this machine")
    server.add_argument("--port", type=int, default=8765)
    server.add_argument("--labels", default=str(LABELS))
    server.add_argument("--set", default=FIRST, choices=[FIRST, "held_out"])
    args = parser.parse_args()
    {"prepare": prepare, "serve": serve}[args.command](args)


if __name__ == "__main__":
    main()
