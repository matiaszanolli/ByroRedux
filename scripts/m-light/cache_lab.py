"""Pure metrics of the radiance cache's measurement gates (RCG-LOD-002, RCG-VAL-003, RCG-UPD-002).

numpy only, no engine and no Mitsuba, so `test_cache_lab.py` runs anywhere. The gates that feed these
live in `gates.py` (`gate_level_step`, `gate_stability`, `gate_convergence`).
"""
from __future__ import annotations

import numpy as np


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
