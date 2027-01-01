# #8130 CTDA GetScriptVariable (53) is unmodelled: 490 actor-listed FO3/FNV packages condition on it

https://github.com/matiaszanolli/ByroRedux/issues/8130
State: open
Labels: bug, medium, ai, scripting, game:fnv, game:fo3

Found while running the M42 Phase 1 gates (#8053).

`GetScriptVariable` (CTDA function 53) is not in the condition catalog (`crates/scripting/src/condition/catalog.rs`). `GetQuestVariable` (79) is.

**Reach** (raw `CTDA` scan of the vanilla masters, `PACK` records):

| Master | Packages that use 53 | Of those, on an actor's `PKID` list |
|---|---|---|
| `FalloutNV.esm` | 296 | 204 |
| `Fallout3.esm` | 290 | 286 |

This counts packages that carry the condition, not packages whose outcome changes. Dialogue, quest and perk conditions were not counted.

**Example:** FNV `HVInitiateTargetPractice` (`000D76E3`) conditions on `GetScriptVariable(000E2FB8, 3) == 0`. `pack.ambient` shows it `conditions fail (NOT fully modelled) -> declines: unmodelled-condition` for `HVInitiateStanton` in `HiddenValley01` at every hour tried. It is the only FNV volley-fire Crouch To Reload package an actor lists, so it blocks that live leg of #8053.

**Related:** `docs/engine/vats.md` also records 53 as unmodelled (one camera path). #6251 and #6460 are the earlier cases of the catalog lagging the ObScript VM's getters.

## Completeness Checks
- [ ] **SIBLING**: Other variable getters checked against the catalog
- [ ] **TESTS**: A regression test pins the function's value and its unresolved-reference behaviour
