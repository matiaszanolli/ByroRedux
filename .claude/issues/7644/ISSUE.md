# #7644: MODS-D2-24: Several catalog reasons are stale in the other direction

Labels: low, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

83a4eb7cf and 2831d317a are ancestors of HEAD and index.rs/cell/index.rs overlay QUST, LCTN, CELL, DIAL and WRLD partial forms; list_merge.rs:43-47 says LCTN and QUST still follow legacy for list merging; S5's reason still calls file-backed and JDB storage unsupported although JsonUtil and the JContainers host serve them.

### Correction (this overrides the finding text below where they differ)

Resolving the part the finding left unchecked: the per-entry list merge is still not extended to locations and quests (`crates/plugin/src/esm/records/list_merge.rs`, module doc: they "still follow `legacy`"). So in T2.necessity, "locations and quests are still last-wins" for list merging remains true; only the condition "until partial forms are overlaid" is out of date, and the reason must not be rewritten to claim these two now merge. R2's sentence that partial forms replace the record whole is stale (QUST, LCTN, CELL, DIAL and WRLD are overlaid). The same stale text is also in PRD LMC-REC-003 (docs/prd/legacy-mod-compatibility.md, around line 618) as well as `docs/engine/plugin-loading.md:115`.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:49,394,657`
- **Mechanism**: R2, S5, T2.necessity
- **Game**: fo4, starfield (R2, T2); skyrim (S5)
- **Status**: NEW
- **Description**: R2 says partial forms "are not overlaid … they replace it whole". `2831d317a` overlays QUST and LCTN and `83a4eb7cf` extends inheritance (CELL and WRLD through `inherit_partial_forms`). T2.necessity's "until partial forms are overlaid" is outdated; I did not check whether location and quest list merge now works. `plugin-loading.md:115` repeats the R2 text. S5 says file-backed and JDB storage are "unsupported until Phase 3", but JsonUtil and JContainers are served (PRD revisions 46 and 48). A disposition or reason change needs a version bump (LMC-CLS-005).
- **Suggested Fix**: Refresh the reasons, bump the versions and regenerate §3.1.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
