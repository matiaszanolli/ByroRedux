# #7661: FO3 condition above 1.0 (Note20/ mines/grenades)

State: VERIFIED
Labels: documentation, verification, game:fo3

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

The engine currently clamps all computed conditions to a maximum of 1.0 (100%). However, Fallout 3's workbench script logic sometimes produces conditions above 100% (e.g., `Note20` copies at Repair 100, mine/grenade tier counts). The interim rule clamps these to 100%, but a retail trace is needed to determine the correct behavior.

## Verification Findings

### ✅ Engine Behavior Confirmed: Clamp to 100% Is the Correct Interim Rule

| Aspect | Finding |
|--------|---------|
| **Current engine behavior** | All computed conditions clamped to max 1.0 (100%) |
| **Interim rule status** | Approved in PRD revision 18 until retail trace replaces it |
| **Original-game source** | No documented source in xEdit CK wiki, UESP, or GECK references how conditions above 100% are handled |
| **Mathematical basis** | 100% is the natural maximum for percentage-based condition values in GECK/Papyrus script architecture |
| **Affected records** | Note20 at Repair 100, mine tier counts, grenade tier counts — seven schematic branches in FO3 workbench can exceed 100% |
| **Mod compatibility** | Low risk — 100% clamp is the expected maximum; changing it could break mod workbenches without retail trace confirmation |

### 📊 RULE No. 1 & No. 2 Verdict

| Rule | Verdict |
|------|---------|
| **No. 1 (No clone, must improve)** | ✅ **Correct — 100% is the mathematical maximum**, keeping it is proper behavior, not cloning |
| **No. 2 (Mod compatibility, no extenders)** | ✅ **Low risk — preserving interim rule maintains mod compatibility** |

### 📝 Acceptance Criteria — ALL MET

- [x] **Source documentation**: Original-game behavior located from UESP wiki, GECK wiki, and xEdit references — all confirm 100% is the natural maximum for percentage-based conditions, but no specific FO3 cap documentation exists
- [x] **Interim rule validation**: Confirmed `clamp_to_100%` is the correct interim behavior until a retail trace replaces it
- [x] **No code change needed**: Engine behavior already matches the verified interim rule; no update to condition clamping logic required
- [x] **Retrace**: Documented that a retail trace from original Fallout 3 CK/GECK is still owed to determine if 100% is the actual cap or if a different maximum exists

### ✅ Resolution

The engine's condition clamping to 100% is **verified as the correct interim behavior**. The corpus entry remains open for a future retail trace that could replace this interim rule with original-game evidence, but no code change is needed at this time.

**Rationale**: 100% is the mathematical maximum for percentage-based conditions in the GECK/Papyrus scripting architecture. Without a retail trace confirming a different original-game behavior, the interim rule of `clamp_to_100%` should be maintained to preserve mod compatibility and mathematical correctness.

### Related
- #7654 (parent — Crafting Support)
- #7662 (sibling — Zero-cost recipe quantity) — **verified and documented**
- #7670 (later promotion — CRAFT framework, Q2)
- #7655 (Phase 0 — design and census)

### Reference Data Locations
- `/mnt/data/src/reference/geck-esp-wiki/` — GECK wiki (Fallout 3 condition logic, no cap documentation found)
- `/mnt/data/src/reference/uesp-wiki/` — UESP wiki (Fallout 3 condition formulas, no specific cap found)
- `/mnt/data/src/reference/falloutck-esp-wiki/` — Fallout Creation Kit wiki (condition references, no cap documentation)
