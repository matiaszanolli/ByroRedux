# #8072: TD3-2026-12-23-02: Crafting status prose still says Phase 1 is in progress and "nothing is built", after #7656-#7658 closed

Labels: low, gameplay, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `ROADMAP.md:314` (crafting row: "**Phase 1 in progress (#7656)** ... #7656 stays open on one item: ... (CRFT-UI-002)"); `docs/engine/crafting.md:3-9` ("**Status**: DESIGN (Phase 0, 2026-11-30) ... Nothing here is built beyond the Skyrim path"); `docs/engine/index.md:78` (same status text); `docs/engine/crafting.md:88` (§4 names the resource `CraftingCatalog`; the code has `CraftingBook` and `CraftingSession`)
- **Status**: NEW
- **Age**: #7656 closed COMPLETED 2026-12-12 (`gh issue view 7656`); #7657 and #7658 closed 2026-12-06; the same row already says "Phase 2 landed" and "Phase 3 landed and closed", so the row contradicts itself
- **Effort**: trivial per file (ROADMAP is at its 800-line cap, so the edit must not add a line)
- **Description**: `byroredux/src/crafting/{transaction,modify,sourcing,schematics}.rs` and `crafting-fnv.sh` / `-fo3.sh` / `-fo4.sh` are built and live-gated. The design doc's header still reads as a Phase 0 document and says §4's catalog and §7's transaction are unbuilt; the ROADMAP row calls Phase 1 in progress although its tracking issue is closed.
- **Evidence**: `gh issue view 7656 --json state,closedAt` (CLOSED 2026-12-12); `ls byroredux/src/crafting/`; `grep -rn "CraftingCatalog" byroredux crates` is empty.
- **Impact**: An auditor or contributor reading the index treats a shipped, gated subsystem as design-only, and Phase 1 as open work.
- **Suggested Fix**: Re-state the ROADMAP row's Phase 1 as closed (keep CRFT-UI-002 as the named leftover if it is still open in the PRD); set the `crafting.md` header and index row to "BUILT through Phase 3; Phase 4 (#7659) open"; either rename `CraftingCatalog` in §4 or note it as the design name of `CraftingBook`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
