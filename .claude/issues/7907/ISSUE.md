# #7907 — SK-D3-2026-12-07-02: A held torch never flickers, although `Torch01` authors Flicker

Labels: low, gameplay, renderer, legacy-compat, game:skyrim, bug

**Source**: `docs/audits/AUDIT_SKYRIM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: NPC equip (hand equipment, held torch)
- **Location**: `byroredux/src/held_torch.rs:199-219` (`torch_light`)
- **History**: NEW (`b1756759e`)
- **Description**: `torch_light` builds the `LightSource` by hand and its doc says it is translated "as a placed light of the same record is". It is not: a placed light goes through `attach_esm_light` (`cell_loader/references/synth_child.rs`), which also calls `canonical_light_animation_flags` and `attach_light_flicker_if_needed`. The held light gets no `LightFlicker`.
- **Evidence**: all three carryable `Skyrim.esm` lights author the Flicker bit: `Torch01` `0001D4EC` flags `0x000B`, `Torch01Shadow` `00036343` `0x100B`, `SovngardeWarmLight` `000C82C7` `0x000B`. `canonical_light_animation_flags(Skyrim, 0x0B)` keeps `0x08`.
- **Impact**: the torch in the player's hand is a steady lamp while the same record placed in a sconce flickers.
- **Related**: #7482.
- **Suggested Fix**: attach the flicker through the shared helper (or call `attach_esm_light` and drop the hand-built copy), keeping the system's per-frame transform write for the position.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
