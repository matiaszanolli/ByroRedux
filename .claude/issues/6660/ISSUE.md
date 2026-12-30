Part of #6634. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/ai-packages-completion.md#9-delivery-sequence). Depends on the [PACKAL](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/packal.md) design, on Phase 0 (the FO4 / Starfield leaf names, Skyrim's chair-entry source) and on Phase 1 (decline lines AIP-DX-001 / AIP-DX-002; AIP-SEAT-001's lean fix lands before AIP-SIT-002 makes it live). AIP-CAST-003 reuses the cast runtime AIP-CAST-001 builds (Phase 4); whichever phase lands first builds that runtime on `cast_spell`. Starfield's furniture role (AIP-SIT-003) reads the `RACE` subgraph decode that #6621 corrects. Wave 2: Skyrim (LE / SE / AE) and Fallout 4; Starfield tree packages share the driver (AIP-TREE-008).

The Skyrim half of AIP-DX-004 is not named in §9's Phase 3 list, but this phase's exit requires that test, so it is tracked here.

## Acceptance Criteria
- [ ] AIP-TREE-001: the ambient driver chooses a tree package's leaf by evaluating each candidate leaf's own conditions, in tree order
- [ ] AIP-TREE-002: a `Travel` leaf installs `TravelBehavior`, its destination resolved through the Scene driver's `input_destination`, made shared rather than duplicated
- [ ] AIP-TREE-003: `Sleep` and `Eat` leaves install `SleepBehavior` and `EatBehavior`, located by the leaf's `Location` input
- [ ] AIP-TREE-004 (SHOULD): `Sit` and `UseIdleMarker` leaves install the seat runtime (with AIP-SIT-002 / AIP-SIT-003)
- [ ] AIP-TREE-005: a `ForceGreet` leaf on an actor's own package list installs the Dialogue behaviour under the #5376 rule (fully modelled conditions only)
- [ ] AIP-TREE-006 (SHOULD): `Follow`, `Escort`, `Guard`, `Wander` (root leaf only) and `Flee` leaves install their FO3/FNV counterparts' components
- [ ] AIP-TREE-007: any other leaf produces a decline line with reason `no-runtime` and the leaf name
- [ ] AIP-TREE-008: FO4 and Starfield tree packages go through the same ambient driver code path as Skyrim; per-game leaf-name or input-layout differences are resolved at the `PackRecord` decode, never in the driver
- [ ] AIP-SIT-002: Skyrim SE seating produces a seated pose from the game's own data, the furniture-enter HKX clip or graph furniture state Phase 0 identified (§7.2 *Skyrim sit live*: new `docs/smoke-tests/m42-skyrim-ambient.sh`, `--bench-hold` into `WhiterunBanneredMare` at a sandbox hour, `entities(Seated)` non-empty)
- [ ] AIP-SIT-003 (SHOULD): FO4 and Starfield seating drives the actor's behaviour graph into its furniture state (`SRAF` role 2) through the path `graph_locomotion_system` uses, at the AIP-SEAT-007 positions
- [ ] AIP-SIT-004: seating resolves its clip through one per-game lookup at the asset boundary (`anim_clips.rs`); seat systems do not read the game kind
- [ ] AIP-SEAT-007: on FO4 and Starfield, a furniture reference's sit positions come from its `FURN` `SNAM` marker parameters (offset, Rotation Z, keyword), translated into `FurnitureMarker` at the plugin boundary (§7.2 *FO4 furniture positions*: a `crates/plugin` test on a `FURN` fixture transcribed from `Fallout4.esm`)
- [ ] AIP-CAST-003 (SHOULD): a Skyrim+ `UseMagic` leaf installs the cast runtime, `CastTimeMin/Max` and `CoolDownTimeMin/Max` bounding the cadence and `HoldWhenBlocked` withholding the cast while an actor other than the target is in the way
- [ ] AIP-DX-004 (FO4): an ignored real-data test on `Fallout4.esm` reports install and decline counts per leaf, run with data present
- [ ] AIP-DX-004 (Skyrim): `real_skyrim_esm_ambient_packages_now_resolve_for_previously_blind_npcs` reports install and decline counts per leaf, every PKID-referenced package installing or declining with a reason, the skip line absent (§7.2 *Skyrim tree*)
- [ ] §7.2 *Existing FNV gates* still pass
- [ ] Skyrim and FO4 install rates and decline breakdowns (§8) published in the ROADMAP M42 row

**Exit:** the Skyrim and FO4 real-data tests report an install rate with no package outside a §3 class, `m42-skyrim-ambient.sh` passes, and the §7.2 FO4 furniture-position test passes.