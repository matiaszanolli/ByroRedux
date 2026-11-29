#!/usr/bin/env python3
"""Capture or compare the Oblivion boundary benchmark from #7537."""

import argparse
from dataclasses import dataclass
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys
from typing import Iterable


ROOT = Path(__file__).resolve().parents[1]
PROFILE = "oblivion-boundary-4070ti"
GPU = "NVIDIA GeForce RTX 4070 Ti"
FRAMES = 900
WARMUP = 240
MIN_SAMPLES = 600
PHASE_SAMPLE = re.compile(
    r"gpu_geometry phases: main=(\d+(?:\.\d+)?)ms .*? gc_models=(\d+(?:\.\d+)?)ms\(true\)"
)
OBLIVION_MASTER = re.compile(r"Parsing plugin 1/1 '(?:[^']*/)?Oblivion\.esm' ")
ENGINE_EXIT = "# bench-gpu-modes engine_exit="
EXPECTED_BENCH = {
    "mode": "renderer-stepped",
    "camera": "grid-cross",
    "upscaler": "taa",
    "rt_tier": "3",
    "render_extent": "1280x720",
    "output_extent": "1280x720",
}


@dataclass(frozen=True)
class Measurement:
    mode: str
    samples: int = 0
    models_ms: float | None = None
    main_ms: float | None = None
    detail: str = "-"


def classify(lines: Iterable[str]) -> Measurement:
    gpus = []
    oblivion = False
    boundary = False
    immediate = False
    phases = 0
    samples = []
    bench = None
    for line in lines:
        if line.startswith(ENGINE_EXIT):
            status = line.removeprefix(ENGINE_EXIT).strip()
            return Measurement("unclassified", detail=f"engine exit {status}")
        if bench is not None:
            continue
        if line.startswith("bench: "):
            bench = dict(re.findall(r"(?:^|[\s\[])(\w+)=([^\s\]]+)", line))
            continue
        if gpu := re.search(r'Selected GPU: "([^"]+)"', line):
            gpus.append(gpu[1])
        if OBLIVION_MASTER.search(line):
            oblivion = True
        if "Exterior world context built: worldspace 'tamriel' (target (0,0) ±1)" in line:
            boundary = True
        if "Swapchain created:" in line and "present_mode IMMEDIATE " in line:
            immediate = True
        if "gpu_geometry phases:" in line:
            phases += 1
            if WARMUP < phases <= FRAMES and (match := PHASE_SAMPLE.search(line)):
                main, models = map(float, match.groups())
                if main > 0 and models > 0:
                    samples.append((main, models))

    if not bench:
        return Measurement("unclassified", detail="missing bench summary")
    if (
        gpus != [GPU]
        or not (oblivion and boundary and immediate)
        or any(bench.get(key) != value for key, value in EXPECTED_BENCH.items())
        or not re.fullmatch(r"0/0/0/[1-9][0-9]*", bench.get("rt_tier_hist", ""))
        or not bench.get("frames", "").isdecimal()
        or int(bench["frames"]) < FRAMES
    ):
        return Measurement("out-of-profile", detail="fixture or GPU does not match")
    if len(samples) < MIN_SAMPLES:
        return Measurement("unclassified", len(samples), detail="insufficient active phase samples")

    main, models = map(median, zip(*samples))
    # Leave a gap between the observed clusters and reject values outside
    # their neighborhoods. The outcome being compared never labels its run.
    if 1.0 <= models < 2.0:
        return Measurement("fast", len(samples), models, main)
    if 3.0 < models <= 4.0:
        return Measurement("slow", len(samples), models, main)
    return Measurement("unclassified", len(samples), models, main, "model median outside both bands")


def read_log(path: Path) -> Measurement:
    with path.open(encoding="utf-8", errors="replace") as handle:
        return classify(handle)


def number(value: float | None) -> str:
    return "-" if value is None else f"{value:.3f}"


def report(rows: list[tuple[str, Path, Measurement]]) -> None:
    print(f"# profile={PROFILE}")
    print("arm\tgpu_mode\tsamples\tgc_models_p50_ms\tmain_render_p50_ms\tlog\tdetail")
    for arm, path, run in rows:
        print(
            arm, run.mode, run.samples, number(run.models_ms), number(run.main_ms),
            path, run.detail, sep="\t",
        )


def compare(rows: list[tuple[str, Path, Measurement]]) -> int:
    report(rows)
    print("\ngpu_mode\treference_n\tcandidate_n\treference_p50_ms\tcandidate_p50_ms\tdelta_ms")
    matched = False
    for mode in ("fast", "slow"):
        reference, candidate = (
            [
                run.main_ms for label, _, run in rows
                if label == arm and run.mode == mode and run.main_ms is not None
            ]
            for arm in ("reference", "candidate")
        )
        if not reference and not candidate:
            continue
        ref = median(reference) if reference else None
        cand = median(candidate) if candidate else None
        delta = cand - ref if cand is not None and ref is not None else None
        matched |= delta is not None
        print(mode, len(reference), len(candidate), number(ref), number(cand), number(delta), sep="\t")
    if not matched:
        print("bench-gpu-modes: no mode has both a reference and a candidate", file=sys.stderr)
    return 0 if matched else 1


def capture(engine: Path, data: Path, out: Path, runs: int) -> int:
    engine, out = engine.resolve(), out.resolve()
    assets = ["Oblivion.esm", "Oblivion - Meshes.bsa", "Oblivion - Textures - Compressed.bsa"]
    for asset in assets:
        if not (data / asset).is_file():
            raise FileNotFoundError(data / asset)
    if not os.access(engine, os.X_OK):
        raise ValueError(f"release engine is not executable: {engine}")
    out.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("BYROREDUX_FIXED_DT", None)
    env.update(
        XDG_SESSION_TYPE="x11", BYROREDUX_PRESENT_MODE="immediate",
        BYRO_PROFILE="1", RUST_LOG="info",
    )
    command = [
        "xvfb-run", "-a", "-s", "-screen 0 1920x1080x24", "timeout", "600", str(engine),
        "--esm", assets[0], "--grid", "0,0", "--radius", "1", "--wrld", "Tamriel",
        "--bsa", assets[1], "--textures-bsa", assets[2], "--upscaler", "taa",
        "--window-size", "1280x720", "--rt-test-ray-quality-tier", "3",
        "--bench-mode", "renderer-stepped", "--bench-camera", "grid-cross", "--fly",
        "--bench-frames", str(FRAMES),
    ]
    rows = []
    for index in range(1, runs + 1):
        path = out / f"run-{index:03}.log"
        # Isolate settings from the user's profile, and from other runs.
        env["XDG_CONFIG_HOME"] = str(path.with_suffix(".config"))
        env["BYROREDUX_SETTINGS_PATH"] = str(path.with_suffix(".settings.toml"))
        print(f"bench-gpu-modes: capturing {path}", file=sys.stderr, flush=True)
        with path.open("x", encoding="utf-8") as log:
            print(f"# profile={PROFILE} engine={engine}", file=log, flush=True)
            status = subprocess.run(
                command, cwd=data, env=env, stdout=log, stderr=subprocess.STDOUT,
            ).returncode
            if status:
                print(f"\n{ENGINE_EXIT}{status}", file=log)
        rows.append(("capture", path, read_log(path)))
    report(rows)
    return int(any(run.mode not in ("fast", "slow") for _, _, run in rows))


def self_test() -> None:
    from contextlib import redirect_stderr, redirect_stdout
    from io import StringIO

    def log(models: str, *, main: str = "10.0", active: bool = True) -> list[str]:
        bench = " ".join(f"{key}={value}" for key, value in EXPECTED_BENCH.items())
        warmup_row = "gpu_geometry phases: main=5.0ms other=1.0ms gc_models=3.5ms(true)"
        phase_row = f"gpu_geometry phases: main={main}ms other=1.0ms gc_models={models}ms({str(active).lower()})"
        return [
            f'Selected GPU: "{GPU}"',
            "Parsing plugin 1/1 'Oblivion.esm' at load-order index 0…",
            "Swapchain created: 1280x720, present_mode IMMEDIATE (available: [IMMEDIATE])",
            "Exterior world context built: worldspace 'tamriel' (target (0,0) ±1)",
            *([warmup_row] * WARMUP),
            *([phase_row] * (FRAMES - WARMUP)),
            f"bench: {bench} frames={FRAMES} rt_tier_hist=0/0/0/{FRAMES - WARMUP}",
        ]

    fast = classify(log("1.4", main="19.0"))
    slow = classify(log("3.4", main="8.0"))
    assert fast == Measurement("fast", FRAMES - WARMUP, 1.4, 19.0)
    assert slow == Measurement("slow", FRAMES - WARMUP, 3.4, 8.0)
    assert classify(log("2.0")).mode == "unclassified"
    assert classify(log("3.0")).mode == "unclassified"
    assert classify(log("0.1")).mode == "unclassified"
    assert classify(log("4.1")).mode == "unclassified"
    assert classify(log("1.4", active=False)).samples == 0
    assert classify(log("1.4")[:-1]).mode == "unclassified"
    assert classify([*log("1.4"), f"{ENGINE_EXIT}124"]).detail == "engine exit 124"
    wrong_gpu = log("1.4")
    wrong_gpu[0] = 'Selected GPU: "NVIDIA GeForce RTX 4090"'
    assert classify(wrong_gpu).mode == "out-of-profile"

    output = StringIO()
    rows = [("reference", Path("ref.log"), fast), ("candidate", Path("candidate.log"), slow)]
    with redirect_stdout(output), redirect_stderr(StringIO()):
        assert compare(rows) == 1
    assert "fast\t1\t0\t19.000\t-\t-" in output.getvalue()
    assert "slow\t0\t1\t-\t8.000\t-" in output.getvalue()

    output = StringIO()
    rows.append(("candidate", Path("same-mode.log"), classify(log("1.3", main="20.5"))))
    with redirect_stdout(output):
        assert compare(rows) == 0
    assert "fast\t1\t1\t19.000\t20.500\t1.500" in output.getvalue()
    print("bench-gpu-modes: self-test passed")


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        return 0
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    inspect = commands.add_parser("classify", help="report one mode per existing engine log")
    inspect.add_argument("logs", type=Path, nargs="+")
    comparison = commands.add_parser("compare", help="compare reference and candidate within each mode")
    for arm in ("reference", "candidate"):
        comparison.add_argument(f"--{arm}", type=Path, nargs="+", required=True)
    launch = commands.add_parser("capture", help="record fresh processes on the #7537 fixture")
    launch.add_argument("out", type=Path)
    launch.add_argument("--engine", type=Path, default=ROOT / "target/release/byroredux")
    launch.add_argument("--data", type=Path, default=Path(os.environ.get(
        "BYROREDUX_OBLIVION_DATA", "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data"
    )))
    launch.add_argument("--runs", type=int, default=1)
    args = parser.parse_args()
    try:
        if args.command == "capture":
            if args.runs < 1:
                parser.error("--runs must be positive")
            return capture(args.engine, args.data, args.out, args.runs)
        if args.command == "compare":
            return compare([
                (arm, path, read_log(path))
                for arm in ("reference", "candidate")
                for path in getattr(args, arm)
            ])
        report([("-", path, read_log(path)) for path in args.logs])
    except (OSError, ValueError) as error:
        parser.exit(2, f"bench-gpu-modes: {error}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
