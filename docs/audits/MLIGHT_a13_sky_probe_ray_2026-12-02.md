# A13: cost of the exterior sky-probe occlusion ray (#7370)

Measured for #7370 and moved here from the reference-lighting PRD (§7.2) at
revision 57; the issue's comments hold the original report.

Since #7370 the ray runs at ray quality tier 1 and above, and tier 0 uses the
SSAO form.

Setup: RTX 4070 Ti, release builds that differ only in the ray condition, both
pinned to tier 0, 960 × 540 with TAA, 120 benchmark frames, three interleaved
runs per build and scene.

| Scene | Median GPU main pass, ray on → off | Median frame wall time, ray on → off |
|---|---|---|
| FNV Goodsprings (`-18,0`) | 4.27 → 3.82 ms | 10.00 → 9.47 ms |
| Skyrim SE Whiterun (`2,-4`) | 3.64 → 3.23 ms | 8.84 → 9.78 ms |
