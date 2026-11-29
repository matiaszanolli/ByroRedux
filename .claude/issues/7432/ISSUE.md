# DLOD-PERF-003: Oblivion frame time rose about 10% with the distant tree ring on; cause not investigated

Labels: renderer,low,performance,game:oblivion,terrain-exterior

Follow-up to #6638 (M35 Phase 2). PRD `docs/prd/distant-lod-completion.md`, DLOD-PERF-003.

## Problem

DLOD-PERF-003 says that on a pinned boundary pose, `main_render` time SHOULD stay within same-machine control noise after the Oblivion and FO3 tree rings land. The Phase 2 exit comment on #6638 (2026-11-08) records that it did not:

- the Oblivion boundary pose's p50 frame time rose from 11.60 ms to 12.84 ms with the tree ring on (about 10%), outside control noise;
- the figure was the same at 209 and at 821 resident tree units, so it was read as a fixed cost that does not scale with tree count;
- the cause was not investigated.

These figures come from that comment. They have not been re-measured since. The comment gives frame time, while the requirement names `main_render`, and it does not say whether the ray quality tier was pinned. An unpinned adaptive ray budget can give two A/B variants different ray work, so the delta needs confirming before its cause is chased.

## Acceptance Criteria

- [ ] DLOD-PERF-003: the A/B (tree ring on and off) is re-run at the current HEAD on the pinned Oblivion boundary pose, with `--rt-test-ray-quality-tier` set, interleaved runs and a same-machine control; `main_render` and frame time are both recorded
- [ ] If the delta is outside control noise, its cause is identified from per-pass GPU timings or CPU timings
- [ ] DLOD-PERF-003: either `main_render` is back within control noise, or the owner's acceptance of the cost is recorded in the PRD's revision log

