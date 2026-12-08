# #7922 — TD2-2026-12-07-03: "Take or build the actor clip provider" is written four times

Labels: low, animation, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/app_step.rs` (`step_vats_playback`, `step_interior_forced_weather`, `step_actor_graphs`, `step_kf_idles`)
- **Age**: fourth copy 5d7ca28e0, 2026-12-04
- **Effort**: small
- **Description**: Each function removes `ActorClipProvider` from the world, builds it from `effective_args()` when absent, uses it and reinserts it, in two different spellings.
- **Evidence**: `.remove_resource::<ActorClipProvider>().unwrap_or_else(|| …build_texture_provider(&args)…)` twice; `try_resource().is_none()` then `insert_resource` then `remove_resource` twice.
- **Impact**: A change to when the provider is rebuilt (for example after an archive is replaced on disk, as the texture streamer does) must be made four times.
- **Suggested Fix**: `fn with_actor_clip_provider(&mut self, f: impl FnOnce(&mut World, &TextureProvider))`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
