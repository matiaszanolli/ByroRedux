# #7995: TD6-2026-12-09-03: The Wave-4 surface footstep and impact sounds are a shipped mechanism whose two sound maps are never filled; IPDS / IPCT are stub parsers

Labels: low, audio, esm-plugin, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `byroredux/src/components/audio.rs:85-172` (`FootstepConfig.surface_sounds`, `ImpactConfig`), `byroredux/src/systems/audio.rs:300-340, 369-475` (`footstep_system` surface lookup, `impact_audio_system`), `byroredux/src/boot/world.rs:270-280`, `crates/plugin/src/esm/records/misc/effects.rs:598-660` (`IpctRecord`, `IpdsRecord`, `parse_ipct`, `parse_ipds`)
- **Status**: NEW as a tech-debt finding. Documented, not tracked by an open issue: `docs/feature-matrix.md:150-157` (rows marked partial) and `ROADMAP.md:395` ("production stays a no-op until content data exists"). The earlier issues (#5711, #5829, #809) are closed.
- **Age**: 886edcded / 441d90c2f / 1291f370a (2026-10-10)
- **Effort**: medium
- **Description**: `FootstepConfig.surface_sounds` and `ImpactConfig.{default_sound, surface_sounds}` are only ever built with `Default` (`boot/world.rs:274-278`); no production code inserts into them (`grep -rn surface_sounds byroredux crates` shows the definitions, `systems/audio.rs` readers, and tests). `footstep_system` therefore always takes the default sound (`select_footstep_sound` never finds a material), and `impact_audio_system` returns at `if default.is_none() && surface_sounds.is_empty()` on every call, so it drains the contact-force events, looks up two colliders per event and then plays nothing. The content that would fill the maps is parsed as a stub: `IpdsRecord` keeps only `material_pair_count` (`(sub.data.len() / 8)`), `IpctRecord` keeps `EDID` and `MODL`; the 12 `(material, IPCT)` pairs and the IPCT sound are dropped. The ROADMAP line calls the track "implemented in full", which reads stronger than the code.
- **Evidence**: `effects.rs:608-645` ("Stub captures EDID + the count of material-IPCT pairs"); `components/audio.rs:140-145` ("The map ships empty until IPDS/IPCT decode lands"); `grep -rn "ImpactConfig" byroredux/src` shows no writer outside tests.
- **Impact**: A whole system (`impact_audio_system`, `PhysicsWorld::take_contact_force_events` consumer, contact-force event collection armed in rapier) runs every frame to produce nothing. The user-visible gap (no per-surface footsteps, no clutter impact sounds) is the documented ◐ row.
- **Related**: #6048 (terrain colliders carry material 0, which would make most exterior surfaces fall back anyway), `docs/engine/esm-records.md:508-522`
- **Suggested Fix**: Either decode IPDS (12 material to IPCT pairs) and IPCT's sound refs and fill both maps at cell load, or open an issue for it and have `impact_audio_system` skip its physics drain while `ImpactConfig` is empty. The ROADMAP wording ("implemented in full") should say "mechanism only".

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
