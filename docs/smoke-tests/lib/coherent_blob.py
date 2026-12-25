"""Coherent-blob count for the A9 day / night mask (#6727; the VLM-INT-002 / -003 gate).

`interior-shafts-content.sh` masks every pixel where noon beats midnight by more than the repeat noise.
A count of that mask cannot tell a shaft from speckle: a noisy edge of a fire volume puts a few hundred isolated
pixels over the threshold on some runs and none on others, around the 0.1 % floor. A sun shaft is one
connected region. `largest_blob_frac` counts that instead: open the mask with a 3x3 square (so lone pixels
and one-pixel lines go), then take the largest 8-connected component as a share of the frame.

numpy only. The labelling runs on row runs, so a sparse mask costs its run count, not its pixel count.
The opening treats pixels outside the frame as unset, as `scipy.ndimage.binary_opening` does by default;
the self-test below is checked against that function by hand-worked cases, and the A9 notes record a
pixel-for-pixel comparison against it on every capture of the 2026-12-24 matrix.

Usage as a library: `sys.path.insert(0, "<smoke-tests>/lib"); from coherent_blob import largest_blob_frac`.
Usage as a tool: `python3 coherent_blob.py` runs the self-test.
"""
from __future__ import annotations

import numpy as np


def open_3x3(mask: np.ndarray) -> np.ndarray:
    """Binary opening with a 3x3 square: erosion, then dilation, outside the frame unset."""
    m = np.asarray(mask, dtype=bool)
    h, w = m.shape
    padded = np.zeros((h + 2, w + 2), dtype=bool)
    padded[1:-1, 1:-1] = m
    eroded = np.ones((h, w), dtype=bool)
    for dy in range(3):
        for dx in range(3):
            eroded &= padded[dy:dy + h, dx:dx + w]
    padded[:] = False
    padded[1:-1, 1:-1] = eroded
    opened = np.zeros((h, w), dtype=bool)
    for dy in range(3):
        for dx in range(3):
            opened |= padded[dy:dy + h, dx:dx + w]
    return opened


def largest_component_px(mask: np.ndarray) -> int:
    """Pixels in the largest 8-connected component of `mask` (0 for an empty mask)."""
    m = np.asarray(mask, dtype=bool)
    h, w = m.shape
    if not m.any():
        return 0
    # Row runs. `np.nonzero` walks row-major, so the k-th start and the k-th end belong to one run.
    padded = np.zeros((h, w + 2), dtype=np.int8)
    padded[:, 1:-1] = m
    edges = np.diff(padded, axis=1)
    run_rows, starts = np.nonzero(edges == 1)
    _, ends = np.nonzero(edges == -1)  # exclusive
    starts, ends = starts.tolist(), ends.tolist()
    first = np.searchsorted(run_rows, np.arange(h + 1)).tolist()  # first run of each row
    parent = list(range(len(starts)))
    size = [e - s for s, e in zip(starts, ends)]

    def find(i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    largest = max(size)
    for y in range(h - 1):
        i, i_end = first[y], first[y + 1]
        j, j_end = first[y + 1], first[y + 2]
        while i < i_end and j < j_end:
            # Runs [starts, ends) in adjacent rows touch when some pixel of one is within one column of the other.
            if starts[i] <= ends[j] and starts[j] <= ends[i]:
                a, b = find(i), find(j)
                if a != b:
                    parent[b] = a
                    size[a] += size[b]
                    largest = max(largest, size[a])
            if ends[i] < ends[j]:
                i += 1
            else:
                j += 1
    return largest


def largest_blob_frac(mask: np.ndarray) -> float:
    """Share of the frame covered by the largest coherent blob of `mask` (3x3 opening, 8-connected)."""
    m = np.asarray(mask, dtype=bool)
    return largest_component_px(open_3x3(m)) / m.size


def _frame(h: int = 12, w: int = 16) -> np.ndarray:
    return np.zeros((h, w), dtype=bool)


def self_test() -> None:
    # Nothing, a lone pixel and a one-pixel line leave no blob.
    assert largest_component_px(_frame()) == 0
    m = _frame(); m[5, 5] = True
    assert largest_blob_frac(m) == 0.0
    m = _frame(); m[6, 2:14] = True
    assert largest_blob_frac(m) == 0.0
    m = _frame(); m[1:11, 7] = True
    assert largest_blob_frac(m) == 0.0
    # A 3x3 block survives the opening whole; speckle beside it does not count.
    m = _frame(); m[4:7, 4:7] = True; m[0, 0] = m[11, 15] = m[9, 2] = True
    assert largest_component_px(open_3x3(m)) == 9
    assert largest_blob_frac(m) == 9 / m.size
    # Two blocks touching only at a corner are one 8-connected blob.
    m = _frame(); m[0:3, 0:3] = True; m[3:6, 3:6] = True
    assert largest_component_px(m) == 18
    # Two blocks with a one-pixel gap between them are two blobs; the larger counts.
    m = _frame(); m[0:3, 0:3] = True; m[0:4, 4:8] = True
    assert largest_component_px(m) == 16
    # A U shape joins at its bottom row: one component, found although its arms start as separate runs.
    m = _frame(); m[0:8, 1:4] = True; m[0:8, 6:9] = True; m[6:9, 1:9] = True
    assert largest_component_px(m) == int(m.sum())
    # A component that two runs of one row reach from different sides of a lower run.
    m = _frame(); m[0, 0:2] = True; m[0, 4:6] = True; m[1, 1:5] = True
    assert largest_component_px(m) == 8
    # The opening keeps a block on the frame edge, and a full frame comes back whole.
    m = _frame(); m[0:3, 0:3] = True
    assert largest_component_px(open_3x3(m)) == 9
    assert largest_blob_frac(np.ones((12, 16), dtype=bool)) == 1.0
    # Scattered speckle at A9's scale: 3,000 isolated pixels in a 720p frame are not a blob.
    rng = np.random.default_rng(7)
    m = np.zeros((720, 1280), dtype=bool)
    m[rng.integers(0, 720, 3000), rng.integers(0, 1280, 3000)] = True
    assert largest_blob_frac(m) == 0.0
    # A 30 x 40 block is 1,200 pixels, 0.13 % of the frame.
    m = np.zeros((720, 1280), dtype=bool); m[100:130, 200:240] = True
    assert abs(largest_blob_frac(m) - 1200 / m.size) < 1e-12


if __name__ == "__main__":
    self_test()
    print("coherent_blob self-test: ok")
