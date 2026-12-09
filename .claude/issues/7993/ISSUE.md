# #7993: TD6-2026-12-09-01: `AnimationClip::derived_motion` and its four `MOT-DATA` types are never written, and the doc names a builder that does not exist

Labels: low, animation, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/core/src/animation/types.rs:260-335` (`DerivedMotionRecord`, `DisplacementSource`, `CapsuleDrivingSpan`, `CapsuleDrivingSource`, the `Default` impl), `crates/core/src/animation/types.rs:404-407` (the `derived_motion` field); 54 `derived_motion: None` literals (24 outside test files and `animation/mod.rs`, whose 26 are in its test module) in `byroredux/src/{anim_convert,player_body,scene/nif_loader,asset_provider/{animation,actor_graph},systems/{cinematic,door,animation,vats_anim},debug_load,npc_spawn/resumable/mod,cell_loader/spawn}.rs`, `crates/core/src/animation/{mod,registry}.rs`, `crates/scripting/src/obscript_anim.rs`, `crates/save/src/validate.rs`
- **Status**: NEW (related open tracking issue: #7435, the natural-movement PRD; the uncompiled consumers are TD8-2026-12-09-02)
- **Age**: d20818e7c (2026-12-07), made to compile again by acb2ded87 / 9f0da8c35 (2026-12-08)
- **Effort**: small
- **Description**: The field doc says "Computed once at import by `build_derived_motion_record`". `grep -rn build_derived_motion_record` finds only that doc line; the function does not exist. No production code builds a `DerivedMotionRecord` (the only constructor is `Default`, which nothing calls) or sets `derived_motion` to anything but `None`. The one reader is `byroredux/src/systems/transition.rs:162-163` (`from_clip.derived_motion`, `to_clip.derived_motion`), and that file is not in any `mod` tree (TD8-2026-12-09-02). So the field costs an `Option<DerivedMotionRecord>` slot and a `derived_motion: None` line in every `AnimationClip` literal, and the 2026-12-08 CI break (`missing derived_motion field in several AnimationClip initializers`) came from exactly that. The whole `MOT-DATA` data model sits in compiled core code with zero producers and zero live readers.
- **Evidence**: `grep -rnw "DerivedMotionRecord" crates byroredux --include=*.rs` returns the definition, its `Default` impl, one re-export (`crates/core/src/animation/mod.rs:39`) and nothing else. `grep -rn "derived_motion" ... | grep -v "derived_motion: None"` returns the field definition and the two reads in the uncompiled `transition.rs`.
- **Impact**: A public core API (the field is `pub`, the types are re-exported) that looks populated and is not. Anyone adding a consumer will read `None` for every clip. Each new `AnimationClip` literal must carry the dead field (54 sites).
- **Related**: TD8-2026-12-09-02, TD8-2026-12-09-02 (uncompiled `systems/gait.rs`, `systems/transition.rs`, empty `register_pre_physics_systems`), #7435, `docs/prd/character-movement.md` §5.3 (`MOT-DATA`)
- **Suggested Fix**: Either land the producer (`build_derived_motion_record` at clip import, with the movement work) or take the field and the four types out until it lands, and rename the doc line to say "not yet built". If the movement phases are close, at least change the doc so it does not name a function that is not there.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
