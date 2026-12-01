# #7682 AI-2-02: Travel to a Near Linked Reference (PLDT type 6) anchors on where the actor stands: 100 FNV and 20 FO3 Travel packages, 282 FNV actors

**Labels**: medium,ai,gameplay,game:fnv,game:fo3,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 2 (Near Editor Location family: a mover that anchors on the current position and ignores the PLDT type)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:469-497` (Travel arm: `target_form_id` is `NearReference` only; type 6 maps to `EatSleepLocation::NearLinkedReference` and is then ignored), `byroredux/src/systems/travel.rs:339-368` (`route_toward` / `resolve_destination` read `target_form_id` only)
- **Status**: NEW
- **Trigger**: FNV or FO3, any actor whose active package is a Travel with PLDT type 6: `DefaultTravelToLinkedPackage64`, `VFSBankerTravelToLinkedPackage`, `GamblerTravelToLinkedPackage`, `HVTravelToLinkedPackageWeaponDrawn`, `VProspectorWildTravelAnyLinkedRef`, `FortPraetorianTentGuardTravelToLinked`, `CrucifiedToLinkedPackage`, the Legion / NCR squad `...TravelToSpawnBox` packages. FNV census: 100 Travel packages with type 6 (81 with radius 0), referenced directly by 282 NPC_/CREA records; FO3: 20 packages.
- **Description**: Eat/Sleep resolve type 6 through the actor's own XLKR edge (#5500: `resolve_anchor`, `PackageTargetRegistry::linked_reference`). Travel does not: `from_package` sets `target_form_id: location_reference`, which is `Some` only for `NearReference`, and `radius` falls through `_ => location_radius`. The destination is therefore `pick_wander_target(current position, radius or 512, ..)`: a hash-picked point within 512 units of where the actor stands. The package "arrives" there, tags `Traveled`, fires `report_package_end`, and the actor never goes to its linked reference. This is the same defect #7225 / #7254 / #7262 closed for type 3, for the type the skill's Near Editor Location paragraph does not list.
- **Evidence**: `ai_package.rs:486-497`: `let anchor = location_anchor(package.location); let radius = match anchor { NearCurrentLocation if .. => Some(0.0), NearEditorLocation if .. => Some(0.0), _ => location_radius }; Travel { radius, target_form_id: location_reference, .. }`; `travel.rs:361-367` `resolve_destination(.., behavior.target_form_id, radius.unwrap_or(512), .., package_home(..))`. Same shape, smaller reach: Sandbox type 6 (14 FNV packages, 127 actors: the seat search centres on the actor), Guard 2, Ambush 5, Wander 1, and Escort type 3 (3 FNV / 2 FO3: `EscortBehavior` has no `near_editor_location`, so the lead destination is a hash pick around the actor at the collect-to-lead transition, `escort.rs:340`).
- **Impact**: Strip bankers, gamblers, Fort guards, squads walking to spawn boxes and the like stay where they are (they walk to a point 0 to 512 units away) and report the package finished.
- **Related**: #5500, #7225, #7254, #7262, #5724.
- **Suggested Fix**: Give `TravelBehavior` an anchor kind (or a `linked_reference` flag) resolved at the same first-sight point as `resolve_destination` through `eat_sleep::resolve_anchor`, retry-clocked like a missing reference; carry the same flag on Guard/Ambush/Sandbox/Wander, and `near_editor_location` on Escort.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
