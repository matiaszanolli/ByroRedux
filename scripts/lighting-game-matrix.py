#!/usr/bin/env python3
"""Capture real-content light/actor diagnostics through the local debug protocol.

Run after a release build, under xvfb-run when headless. Only the owned engine
process is changed: local emitter dimmers are set to zero for an on/off capture.
Images require review; a nonempty TLAS alone does not prove correct lighting.
"""

import argparse
import json
import math
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from byro_debug import Engine  # noqa: E402

SCENES = {
    "oblivion": "ICMarketDistrictTheGildedCarafe",
    "fo3": "MegatonMoriartysSaloon",
    "fnv": "GSProspectorSaloonInterior",
    "skyrim_se": "WhiterunBanneredMare",
    "fo4": "DmndDugoutInn01",
    "starfield": "CityCydoniaMainLevel",
}


def capture_scene(repo, out, game, cell, timeout, actor_count, actor_yaw, actor_rise,
                  actor_distance):
    out.mkdir(parents=True, exist_ok=True)
    command = ["--game", game, "--cell", cell, "--fly", "--upscaler", "taa"]
    env = dict(BYRO_VALIDATION="1", BYROREDUX_FIXED_DT="0")
    with Engine(repo, command, out / "engine.log", timeout, env) as engine:
        request, settle = engine.request, engine.settle
        try:
            def view(name, filename):
                request("eval", expr=f"render.debug {name}")
                settle()
                engine.screenshot(out / filename)

            def frame_actor(actor):
                response = request("eval", expr=f"cam.tp {actor['id']}")["data"]
                position = re.search(r"entity \d+ at \(([^)]+)\)", response)
                if position is None:
                    raise RuntimeError(f"cannot frame actor: {response}")
                x, y, z = map(float, position.group(1).split(","))
                # cam.tp aims at the feet. Raise the view to the torso and
                # shorten the offset to avoid nearby interior walls.
                if game == "oblivion":
                    rise, distance = 90, 100
                else:
                    rise, distance = 120, 150
                rise = rise if actor_rise is None else actor_rise
                distance = distance if actor_distance is None else actor_distance
                angle = math.radians(actor_yaw)
                x += math.sin(angle) * distance
                z += math.cos(angle) * distance
                request("eval", expr=f"cam.pos {x} {y + rise} {z}")
                request("eval", expr=f"input.look {actor_yaw} 0")
                request("eval", expr="cam.where")

            settle()
            integrity = request("eval", expr="rt.integrity")["data"]
            masks = request("eval", expr="rt.masks")["data"]
            lights = request("eval", expr="light.dump")["data"]
            actors = request("list_entities", component="EquipmentSlots")["entities"]
            admission_limited = "Scene geometry admission limit reached" in (
                out / "engine.log").read_text(errors="replace")
            result = {"game": game, "cell": cell, "integrity": integrity,
                      "masks": masks, "lights": lights, "actors": actors,
                      "geometry_admission_limited": admission_limited,
                      "actor_view": {"yaw": actor_yaw, "rise": actor_rise,
                                     "distance": actor_distance},
                      "command": engine.command}
            (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
            print(f"{game}: loaded, {len(actors)} actors; capturing images", flush=True)
            view("direct_only", "scene-direct.png")
            view("shadow_visibility", "scene-shadow.png")
            # Store viewpoints before toggling lights, keeping the same world,
            # pose and light order in each actor's matched captures.
            for actor in actors[:actor_count]:
                request("walk_entity", entity=actor["id"], max_depth=5)
                frame_actor(actor)
                view("direct_only", f"actor-{actor['id']}-direct.png")
                view("material_role", f"actor-{actor['id']}-roles.png")
                view("shadow_visibility", f"actor-{actor['id']}-shadow.png")
            emitters = request("list_entities", component="LightSource")["entities"]
            for emitter in emitters:
                request("set_field", entity=emitter["id"], component="LightSource",
                        path="dimmer", value=0.0)
            for actor in actors[:actor_count]:
                frame_actor(actor)
                view("direct_only", f"actor-{actor['id']}-local-off.png")
            result["local_emitters"] = len(emitters)
            (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
            return result
        finally:
            engine.save_transcript(out / "protocol.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("games", nargs="*", default=list(SCENES))
    parser.add_argument("--cell", help="override the cell (one game only)")
    parser.add_argument("--output", default="target/lighting-game-matrix")
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--actors", type=int, default=2)
    parser.add_argument("--actor-yaw", type=float, default=0,
                        help="orbit angle around each actor, in degrees")
    parser.add_argument("--actor-rise", type=float,
                        help="camera height above the actor root, in engine units")
    parser.add_argument("--actor-distance", type=float,
                        help="horizontal camera distance from the actor root")
    args = parser.parse_args()
    if any(game not in SCENES for game in args.games) or (args.cell and len(args.games) != 1):
        parser.error("select known game profiles; --cell requires exactly one game")
    repo = Path(__file__).resolve().parents[1]
    output = (repo / args.output).resolve()
    failed = False
    for game in args.games:
        print(f"capturing {game}", flush=True)
        try:
            result = capture_scene(repo, output / game, game, args.cell or SCENES[game],
                                   args.timeout, args.actors, args.actor_yaw,
                                   args.actor_rise, args.actor_distance)
            print(result["integrity"], flush=True)
            print(result["masks"], flush=True)
            if ("verdict=PASS" not in result["integrity"] or not result["actors"]
                    or result["geometry_admission_limited"]):
                failed = True
                print(f"{game}: incomplete geometry/RT membership or no actor fixture", flush=True)
        except (OSError, RuntimeError, TimeoutError) as error:
            failed = True
            print(f"{game}: {error}", flush=True)
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
