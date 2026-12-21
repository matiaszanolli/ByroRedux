"""Pure metrics of the radiance cache's measurement gates (RCG-LOD-002, RCG-VAL-003, RCG-UPD-002).

numpy only, no engine and no Mitsuba, so `test_cache_lab.py` runs anywhere. The gates that feed these
live in `gates.py` (`gate_level_step`, `gate_stability`, `gate_convergence`).
"""
from __future__ import annotations

import math
import re

import numpy as np

# The engine's default vertical field of view (`Camera::default`, 45 degrees); the lab does not change it.
PLANE_FOV_Y = math.pi / 4
# How far the first surface a bounce path shades lies from the camera, against the plane pixel's own
# distance, as a ratio: the cache level is chosen from the former, so a level boundary on the plane is
# smeared by it. 1.25 is read off the debug view's level transitions on the canopy lab (about 22 of 720
# rows at the first boundary, 6 at the second), not derived.
HIT_SPREAD = 1.25


def level_constants(shader_constants_glsl: str) -> tuple[float, float]:
    """(`RADIANCE_CACHE_LEVEL_BIAS`, `RADIANCE_CACHE_LOGARITHM_BASE`) from the generated
    `shader_constants.glsl`, so the boundaries are the shader's and not a copy of its numbers."""
    found = []
    for name in ("RADIANCE_CACHE_LEVEL_BIAS", "RADIANCE_CACHE_LOGARITHM_BASE"):
        match = re.search(rf"^#define {name}\s+([0-9.eE+-]+)", shader_constants_glsl, re.MULTILINE)
        if match is None:
            raise ValueError(f"{name} is not defined")
        found.append(float(match.group(1)))
    return found[0], found[1]


def level_boundaries(bias: float, base: float, level_count: int) -> list[tuple[int, float]]:
    """(level, camera distance where it starts) for levels 1 to `level_count - 1`: level k starts where
    `log_base(distance / bias)` reaches k, as in `radianceCacheLevel`."""
    return [(k, bias * base ** k) for k in range(1, level_count)]


def plane_row(distance: float, eye_height: float, rows: int, fov_y: float = PLANE_FOV_Y,
              pitch: float = 0.0) -> float:
    """Image row (0 at the top) where the point of a plane `distance` from the camera lies, for a pinhole
    camera `eye_height` over the plane and pitched `pitch` radians down. `rows` is the image height."""
    if distance <= eye_height:
        raise ValueError("a point on the plane is never closer to the camera than the eye height")
    below_horizon = math.atan2(eye_height, math.sqrt(distance * distance - eye_height * eye_height))
    return rows / 2 + (rows / 2) * math.tan(below_horizon - pitch) / math.tan(fov_y / 2)


def boundary_window(distance: float, eye_height: float, rows: int, spread: float = HIT_SPREAD,
                    pitch: float = 0.0) -> tuple[float, float]:
    """(row, gap) of the level boundary at camera `distance`: the row it falls on and half the rows the
    lookups' distance spread smears it over, the rows between `distance / spread` and `distance * spread`."""
    row = plane_row(distance, eye_height, rows, pitch=pitch)
    near = plane_row(distance / spread, eye_height, rows, pitch=pitch)
    far = plane_row(distance * spread, eye_height, rows, pitch=pitch)
    return row, 0.5 * (near - far)


def boundary_jump(profile: np.ndarray, row: float, gap: float, width: int) -> tuple[float, float]:
    """(jump, residual rms) of a profile across a boundary smeared over `gap` rows either side of `row`.

    A line with a shared slope and a separate level either side of the boundary is fitted to the `width`
    samples beyond the smeared region on each side, so a smooth trend is not read as a step; the jump is the
    level on the larger-row side minus the smaller-row side. Raises when either window leaves the profile.
    """
    p = np.asarray(profile, dtype=np.float64)
    lo_end, hi_start = int(round(row - gap)), int(round(row + gap)) + 1
    lo = np.arange(lo_end - width, lo_end)
    hi = np.arange(hi_start, hi_start + width)
    if lo[0] < 0 or hi[-1] >= p.size:
        raise ValueError("the boundary's windows leave the profile")
    idx = np.concatenate([lo, hi])
    design = np.stack([np.ones(idx.size), idx - row, (idx > row).astype(np.float64)], axis=1)
    coef, *_ = np.linalg.lstsq(design, p[idx], rcond=None)
    residual = p[idx] - design @ coef
    return float(coef[2]), float(np.sqrt((residual ** 2).mean()))


def null_jumps(profile: np.ndarray, first: int, last: int, gap: float, width: int,
               avoid: list[float]) -> np.ndarray:
    """`boundary_jump` at every row from `first` to `last` whose windows fit and lie `width + gap + 6` rows
    or more from every row in `avoid`: what the same measure reads where there is no level boundary, the
    noise and curvature the boundary jumps are read against."""
    p = np.asarray(profile, dtype=np.float64)
    out = []
    for r in range(first, last + 1):
        if any(abs(r - b) <= gap + width + 6 for b in avoid):
            continue
        try:
            out.append(boundary_jump(p, float(r), gap, width)[0])
        except ValueError:
            continue
    return np.asarray(out)


def level_step(profile: np.ndarray, window: int = 3) -> tuple[float, int]:
    """(ratio, index) of the largest step in a 1-D luminance profile along the view.

    RCG-LOD-002 asks for the largest adjacent-pixel difference at a level boundary over the same
    difference one pixel away. The boundary rows are not known from the image (the cache is looked up at
    the bounce hit, not the primary surface), so every interior sample is tried: the difference
    `|p[i+1] - p[i]|` over the mean of the `window` differences on either side of it, itself
    excluded. A smooth profile reads about 1 everywhere; a step reads well above. The maximum over
    the profile and where it falls are returned.
    """
    p = np.asarray(profile, dtype=np.float64)
    if p.ndim != 1 or p.size < 2 * window + 3:
        raise ValueError("level_step needs a 1-D profile longer than 2 * window + 2")
    d = np.abs(np.diff(p))
    best, best_i = 0.0, window
    tiny = 1e-12 * max(float(np.abs(p).max()), 1.0)
    for i in range(window, d.size - window):
        around = np.concatenate([d[i - window:i], d[i + 1:i + 1 + window]])
        r = d[i] / max(float(around.mean()), tiny)
        if r > best:
            best, best_i = r, i
    return best, best_i


def relative_temporal_variance(frames: list[np.ndarray], mask: np.ndarray) -> float:
    """Mean over the masked pixels of var_t(L) / mean_t(L)^2 for a stack of luminance frames.

    A dimensionless frame-to-frame variance, so a bright region and a dim one compare. Pixels whose
    temporal mean is zero are left out.
    """
    stack = np.stack([f[mask] for f in frames])  # (frames, pixels)
    mean = stack.mean(axis=0)
    ok = mean > 0.0
    if not ok.any():
        raise ValueError("every masked pixel is black")
    return float((stack.var(axis=0)[ok] / mean[ok] ** 2).mean())


def frames_to_within(samples: list[tuple[int, float]], converged: float, tolerance: float) -> int | None:
    """First sampled frame from which every later sample stays within `tolerance` (relative) of
    `converged`; None when the last sample is outside it."""
    if converged == 0.0:
        raise ValueError("a zero converged value has no relative tolerance")
    inside = [abs(v - converged) <= tolerance * abs(converged) for _, v in samples]
    if not inside or not inside[-1]:
        return None
    first = len(inside) - 1
    while first > 0 and inside[first - 1]:
        first -= 1
    return samples[first][0]
