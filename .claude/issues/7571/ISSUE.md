# #7571 — EXT-D7-2026-11-30-03: A failed `--screenshot` exits 0; `fog-grid-seam.sh` then passes without comparing, and the ground-cover eval accepts the previous run's PNG

**Labels**: medium,terrain-exterior,test-gap,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: MEDIUM
- **Dimension**: Acceptance gates and harness
- **Location**: `byroredux/src/app_events.rs:555-591` (bridge claimed / write failed / timeout are `eprintln!` only); `docs/smoke-tests/fog-grid-seam.sh:46-62` and `:130-153`; `scripts/renderer-eval-groundcover.sh:121-147`
- **Status**: NEW
- **Description**: The engine finishes the bench and exits normally when the CLI screenshot is skipped, times out, or cannot be written (`advance_screenshot_request` returns `false`; no exit code is set on those paths in that function or its caller). Two harnesses do not fully defend against that:
  1. `fog-grid-seam.sh` `capture()` checks only the exit status (`exterior-shafts.sh` also checks `[[ -s png ]]`). The analysis does `if not (out / f"{label}_far.png").exists(): continue` with `worst = 0.0`, so if the `far` capture produces no PNG for a title, that title is silently dropped; if that happens for every title run, the script prints "worst distant-region delta ... 0.00 levels" and exits 0. This is the "0.00 pass" the contract checker names, closed there only for the no-data path. (A missing `a` or `b` PNG does fail, in `load`.)
  2. `renderer-eval-groundcover.sh` writes to a persistent default directory (`target/renderer-eval-groundcover`), never removes `${png}` before launching, and only checks `[[ ! -s "${png}" ]]`. A run whose screenshot fails keeps the earlier PNG, hashes it into the new manifest row beside the new `bench:` / `groundcover:` telemetry (both printed before the screenshot step), and runs the washout check on the old pixels. A self-hosted CI checkout normally cleans untracked files, so the exposure is mainly local re-runs.
- **Evidence**: code paths above. Not reproduced at runtime (needs a GPU run with a failed capture).
- **Impact**: a gate verdict, or a reference manifest row, that was not measured from this run's pixels.
- **Related**: #4482, #4509 (telemetry half already hardened). The skill calls fog verdicts renderer-owned; this is capture handling, so it is filed here.
- **Suggested Fix**: `rm -f` the target PNG before each capture and require `-s` after it in both scripts; make a missing `far` frame a failure. Optionally exit non-zero when a requested `--screenshot` is not written.
- **Tier Violated**: n/a
- **Game Affected**: FNV, Skyrim SE
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The engine only prints on a skipped, failed or timed-out screenshot; `fog-grid-seam.sh` skips a missing `far` frame and the ground-cover eval does not remove an old PNG. Not reproduced live.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
