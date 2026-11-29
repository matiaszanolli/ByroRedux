# #7522: TD6-2026-11-28-02: `pub` library items added in this window have no production caller; several docs name them as the live path

https://github.com/matiaszanolli/ByroRedux/issues/7522
labels: low, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations (overlaps Dim 8; merge there if Dim 8 lists the same items)
- **Location**: see the table
- **Age**: 2026-11-15 to 2026-11-28. **Effort**: small
- **Description**: These are in library crates, so rustc's dead-code lint does not fire.

| Item | Location | Whole-tree non-definition hits | What production does instead |
|---|---|---|---|
| `JcHeap::is_jdb` | `crates/scripting/src/jcontainers.rs:331` (1caa60008) | none | no caller |
| `ListMergeRecord::took_no_ownership` | `crates/plugin/src/esm/records/list_merge.rs:441` (0b4152b92) | none | `byroredux/src/commands/plugins.rs:248,398-409,521` reads `no_ops` / `unchanged` directly |
| `terrain_patch_blas_stats` | `crates/renderer/src/vulkan/acceleration/blas_terrain_patch.rs:246` (ff339f658) | none | stats flow from the return value of `record_terrain_patch_blas` (`context/dispatch_skin_and_cluster.rs:665`) |
| `reset_external_events` | `crates/scripting/src/fragment/external_events.rs:72` (d18f2e665) | `fragment.rs:94` re-export, `fragment/vm/tests.rs:8150` | `byroredux/src/save_io/live_load.rs:515` calls `reset_resource::<ExternalEventRegistrations>`; the unused function's doc describes that load path |
| `AudioWorld::dialogue_lip_sync` | `crates/audio/src/world.rs:530` (b0ec4389d) | `audio/src/tests.rs` only | the face system uses `dialogue_lip_clip`; `docs/engine/dialogue-trees.md:255` names the unused one as what "exposes the bytes" |
| `fuz::voice_payload` | `crates/audio/src/fuz.rs:57` (cd7988507) | audio tests, `tests/voice_corpus.rs`, `commands/assets.rs:200` (in a test module) | `audio/src/cache.rs` calls `voice_container` |
| `allocate_engine_slot` | `crates/scripting/src/load_order.rs:50` (278886579) | its own tests | `cell_loader/load_order.rs:1175` calls `allocate_engine_slot_avoiding`; `charal-oblivion-ruleset.md:1126` names the unused one |
| `EquipmentSlots::equip_left_hand` | `crates/core/src/ecs/components/inventory.rs:382` (50e8e7712) | tests in five files | `scripting/src/hands.rs:379,383` assigns `left_hand` inside `equip_to_hand`, "the one writer of the hands" |
| `show_message_awaiting` | `crates/scripting/src/messages.rs:528` (b35f2881e5) | test code only (`notifications.rs:181-208`) and a source-scan needle | the VM calls `reserve_papyrus_box` then `show_reserved_box` |
| `paired_archives` | `crates/plugin/src/archive_pairing.rs:60` (1623b64f48) | its own tests | `ArchiveDirectory::paired` |
| `Activation::is_unchanged` | `crates/plugin/src/activation.rs:119` (d497bc3e24) | `activation_tests.rs` | no caller |
| `DetectionSettings::fallout3_defaults` | `crates/core/src/stealth/settings.rs:268` (b05218f5da) | one test in `stealth.rs:704` | `DetectionSettings::resolve` |
| `focused` (MenuXml menu) | `crates/menuxml/src/menu.rs:509` (0acdb5c049) | `menuxml/src/tests.rs` | no caller |

- **Evidence**: `grep -rnw <name> crates byroredux tools --include='*.rs'` for each row, with test-module hits dropped; the reachability walk agrees. For `terrain_patch_blas_stats`, `is_jdb` and `took_no_ownership` the same search over `scripts` and `docs` also finds no caller.
- **Impact**: Each is a second spelling next to the live one. Where a doc or doc comment names the unused one (`dialogue_lip_sync`, `allocate_engine_slot`, `reset_external_events`), a reader follows the wrong path.
- **Related**: #6397, #5745, #6987.
- **Suggested Fix**: Delete the no-caller ones; make the test-only wrappers `#[cfg(test)]` or move the tests to the live function, and re-point the two docs.

## Also: TD8-2026-11-28-02: `DebugUiState::crafting_menu_visible` and `barter_menu_visible` lost their only callers to the menu registry

- **Severity**: LOW
- **Dimension**: 8 (belongs with TD6-2026-11-28-02; these two are additional to its table)
- **Location**: `crates/debug-ui/src/lib.rs:328-330`, `:352-354`
- **Age**: orphaned by 3ef0a2cb2 (2026-11-16, Fix #6653, "one menu registry drives menu mode, pause and input"). **Effort**: trivial
- **Labels**: tech-debt
- **Description**: at 995ed089b `byroredux/src/systems/script_queries.rs:69-70` called both. The registry replaced that code. The sibling `*_menu_visible` accessors (inventory, dialogue, message box, chargen) still have callers; these two have none.
- **Evidence**: `git grep -w` at HEAD finds only the two definitions. At 995ed089b each had one definition and one caller. A whole-tree identifier count over `.rs`, shaders, scripts and manifests agrees.
- **Impact**: two accessors that suggest the app still asks the debug UI which barter or crafting page is up. rustc cannot warn, because they are `pub` in a library crate.
- **Related**: #6653, TD6-2026-11-28-02.
- **Suggested Fix**: delete both.

**Checked before filing:** The name search was re-run at b6449ff48: every remaining caller is test code or a re-export. This issue also covers TD8-02 (below).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
