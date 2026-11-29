# #7504: TD3-2026-11-28-06: Shipped Find, dialogue and volumetric work is still listed as open, including in `find_package.rs`'s own module doc

https://github.com/matiaszanolli/ByroRedux/issues/7504
labels: low, ai, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/systems/find_package.rs:17-19,38-39`; `docs/feature-matrix.md:412,246,53`
- **Age**: module doc fcd1cce4a5 (10-24), superseded by 80e21e86a (11-08) and 8be22be31 (11-09). **Effort**: trivial to small
- **Evidence**:
  - Module doc: "Only the kinds the item records can classify: Ammo (13), Alchemy (17) and Food (18...)" and "neither are flora, furniture or the other object types". The same file's `item_kind` (`:80-104`) returns Armor, Book, Ingredient, Misc, Weapon, Key, Apparatus, Flora, Furniture and Container.
  - Gap row `:412`: "NPCs cast spells; find flora/furniture targets". ROADMAP M42: Find "seats on furniture, activates flora and hunts actor classes".
  - Dialogue row `:246`: "single-level topic selection ... full tree + dialogue UI open". `docs/engine/dialogue-trees.md` lists linked and blocking branches as modelled and phases G, L, F and V as landed; ROADMAP M48 says Skyrim and New Vegas conversations run on the games' dialogue menus.
  - Volumetrics `:53`: "REGN-driven per-cell density and god-ray light shafts remain open". `docs/prd/volumetric-lighting.md` §3 rows 2 and 10 mark exterior sun in-scatter and region weather tables "Shipped" (VLM-SH-011 met 11-27). What is still open there is different (rows 7 and 16, and the authored god-ray profiles' feed into the medium).
- **Suggested Fix**: Rewrite the Find scope paragraphs from `item_kind`; update the three rows to the open items the PRDs and ROADMAP name.

**Checked before filing:** The quoted stale text was found again at b6449ff48; the contradicting evidence was not all re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
