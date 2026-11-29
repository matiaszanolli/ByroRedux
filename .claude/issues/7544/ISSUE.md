# #7544: FO4-2026-11-29-D5-01: The feature matrix explains FO4 NPC status with a skeleton that it says is missing but is in the vanilla archive

Labels: low,legacy-compat,game:fo4,doc-rot,documentation

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: LOW
- **Dimension**: Archives + Real-Data Validation (doc claims)
- **Location**: `docs/feature-matrix.md:87-90`, `:104-106`, `:410`
- **Status**: NEW (#7503 covers other contradictions in this file, not these)
- **Description**: The matrix says FO4 humanoid actors are `~` because `character assets\skeleton.nif` is absent
  from vanilla FO4 BA2s, "only `_1stperson` skeleton exists", so "visible skinned geometry awaits a complete
  vanilla skeleton asset". This is false. FO4 spells the folder `characterassets` (no space). The doc names the
  Skyrim spelling. Separately, the same file says FO4 ambient NPC walking is not wired to the behaviour-graph path.
  The scheduled code and the ROADMAP say otherwise.
- **Evidence**: Listing `Fallout4 - Meshes.ba2` shows `meshes\actors\character\characterassets\skeleton.nif`, beside
  the `_1stperson` one. It imports with 129 nodes and 6 attach points; the male and female bodies import skinned.
  `humanoid_skeleton_path` (`byroredux/src/npc_spawn/skeleton_paths.rs:24-26`) already uses that path. The path fix
  is 08cc2d5ab (2026-05-26); the doc text blames to 78540d8ef (2026-06-02), so it was stale when written.
  For walking, `graph_locomotion_system` (added 2026-10-14) is scheduled in
  `byroredux/src/boot/schedule/post_update/ambient_ai.rs`. It feeds `Speed` / `Direction` / `moveStart` /
  `moveStop` to the graph actors the walk-clip system does not drive, and its module doc names FO4. ROADMAP says
  FO4 walk animation runs through the Havok 2014 behaviour graphs. The "not wired" lines blame to a1907371bc
  (2026-10-17).
- **Impact**: The status floor tells readers and audits that FO4 NPCs cannot be visible for lack of a game asset.
  That can stop anyone investigating a real FO4 actor defect. This audit did **not** verify live FO4 NPC rendering
  or walking, so it does not claim the `~` cells should become a tick.
- **Related**: #7503
- **Suggested Fix**: Delete the missing-skeleton explanation and both "walking not wired" statements. Re-measure the
  FO4 NPC column with a live cell before changing its ratings, and give any remaining `~` its real reason.

**Checked before filing (042bdf374):** `skeleton_paths.rs` documents `characterassets` for FO4, and `graph_locomotion_system` is scheduled with FO4 named in its module doc. The archive listing was made during the audit and not repeated. #7503 covers other contradictions in this file.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
