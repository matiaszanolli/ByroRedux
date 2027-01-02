"""Temporal regression for GPU fire lights. Run with Python, numpy and OpenEXR.

Usage: python3 scripts/m-light/fire_response.py OUT --binary target/release/byroredux
Requires Vulkan ray query and an X11 display. Re-evaluate saved captures by
omitting --binary. --measure-only reports a pre-fix baseline without gating.

The fixture injects prescribed emission into the moment producer, before
quantization. It isolates propagation latency from the solver's physical
cooldown. Reported frames are the indices passed to --linear-capture-at.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess

import numpy as np
import OpenEXR

FRAMES = range(8, 80)
CASES = {"off": ("no_derived_lights", 0), "raw_off": ("no_derived_lights", 0x8000),
         "raw": ("fire_response", 0x8000),
         "filtered": ("fire_response", 0)}


def capture(binary, folder, case):
    grid, flags = CASES[case]
    folder.mkdir(parents=True, exist_ok=True)
    # A readback takes two frames. Interleave two runs with identical seeds.
    for phase in range(2):
        frames = FRAMES[phase::2]
        # Never score a stale image if a new readback silently disappears.
        for n in frames:
            (folder / f"{n}.exr").unlink(missing_ok=True)
        args = [binary, "--combustion-lab", "--bench-mode", "renderer-stepped",
                "--bench-camera", "static", "--bench-frames", "84",
                "--window-size", "640x360", "--upscaler", "taa", "--rt-test-no-jitter",
                "--render-debug-mode", "direct", "--rt-test-ray-quality-tier", "3",
                "--linear-capture", str(folder / "{frame}.exr"),
                "--linear-capture-at", ",".join(map(str, frames))]
        env = dict(os.environ, BYRO_LOCAL_GRID_DEBUG=grid, BYROREDUX_RENDER_DEBUG=str(flags))
        with (folder / f"run-{phase}.log").open("w") as log:
            subprocess.run(args, env=env, stdout=log, stderr=subprocess.STDOUT,
                           timeout=300, check=True)


def load(path):
    with OpenEXR.File(str(path)) as image:
        rgb = image.channels()["RGB"].pixels
        if rgb.shape != (360, 640, 3) or not np.isfinite(rgb).all():
            raise ValueError(f"bad linear capture {path}")
        return rgb @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def response(signal):
    """Measure step latency and the phase/amplitude of a period-eight pulse."""
    def lag(y, start, threshold):
        return next((i for i, x in enumerate(y[start:start+12]) if x >= threshold), 12)

    def residual(y, start):
        return {str(d): round(float(y[start+d-1]), 4) for d in (1, 2, 4, 8)}

    left, right, shadow, control = signal.T
    gain = np.mean(left[20:24])
    right_gain = np.mean(right[32:36])
    if not np.isfinite(signal).all() or min(gain, right_gain) <= 1e-5:
        raise ValueError("missing response on one or both floor patches")
    left, right = left / gain, right / right_gain
    # Displacement crosses half the distance between the two plateaus.
    old = np.mean(left[32:36])
    before = np.mean(right[20:24])
    if max(old, before) >= 0.85:
        raise ValueError("the two footprints are indistinguishable")
    # Fit a DC offset to the low/high sequence. A dark surface without
    # actual response must fail even if its apparent phase happens to match.
    wave = left[48:80]
    reference = np.tile([1.] * 4 + [.25] * 4, 4)
    h = np.fft.rfft(wave)[4] / np.fft.rfft(reference)[4]
    return dict(ignition_frames=lag(left, 12, .1), t90_frames=lag(left, 12, .9),
                move_on_frames=lag(right, 24, .5 * (1 + before)),
                move_off_frames=lag(-left, 24, -.5 * (1 + old)),
                extinction_frames=lag(-right, 36, -.1),
                residual=residual(right, 36),
                vacated=residual((left - old) / (1 - old), 24),
                flicker_lag_frames=round(float(-np.angle(h) * 8 / (2 * np.pi)), 3),
                flicker_gain=round(float(abs(h)), 3),
                shadow_peak=float(max(abs(shadow)) / gain),
                control_peak=float(max(abs(control)) / gain))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--measure-only", action="store_true")
    args = parser.parse_args()
    root = args.output.resolve()
    if args.binary:
        for case in CASES:
            capture(args.binary.resolve(), root / case, case)
    # Room-space ROIs for the fixed lab view, in pre-bloom pixels.
    regions = [(205, 249, 260, 279), (380, 249, 435, 279),
               (292, 135, 348, 153), (20, 40, 80, 84)]
    def sequence(case):
        rows = np.zeros((FRAMES.stop, len(regions)))
        for frame in FRAMES:
            y = load(root / case / f"{frame}.exr")
            rows[frame] = [y[t:b, l:r].mean() for l, t, r, b in regions]
        return rows

    results = {}
    for case in ("raw", "filtered"):
        delta = sequence(case) - sequence("raw_off" if case == "raw" else "off")
        np.savetxt(root / f"{case}.csv", np.column_stack((list(FRAMES), delta[FRAMES])),
                   delimiter=",", header="frame,left,right,shadow,control")
        results[case] = response(delta)
    print(json.dumps(results, indent=2, allow_nan=False))
    if not args.measure_only:
        for case, result in results.items():
            if max(result["ignition_frames"], result["t90_frames"], result["move_on_frames"],
                   result["move_off_frames"], result["extinction_frames"]) > 1:
                raise SystemExit(f"{case}: late response")
            stale = max(abs(result[key][str(frame)])
                        for key in ("residual", "vacated") for frame in (4, 8))
            if stale > .1 or abs(result["flicker_lag_frames"]) > 1:
                raise SystemExit(f"{case}: stale illumination")
            if not .55 <= result["flicker_gain"] <= 1.8:
                raise SystemExit(f"{case}: flicker response outside calibrated range")
            if max(result["control_peak"], result["shadow_peak"]) > .2:
                raise SystemExit(f"{case}: unexpected response outside the lit patches")
        raw = results["raw"]["flicker_gain"]
        if abs(results["filtered"]["flicker_gain"] / raw - 1) > .15:
            raise SystemExit("temporal reuse distorted flicker amplitude")


if __name__ == "__main__":
    main()
