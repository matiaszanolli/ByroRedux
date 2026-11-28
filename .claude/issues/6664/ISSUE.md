# #6664: Legacy mod compatibility — tracking (PRD legacy-mod-compatibility)

Tracking issue for **M46 / LMC — Legacy mod compatibility**, the promise in [`docs/prd/legacy-mod-compatibility.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/legacy-mod-compatibility.md) (APPROVED 2026-11-03, rev 4). This is the umbrella PRD; its Phase 1 is ROADMAP milestone **M46** (Full plugin loading).

Mods made for Oblivion, Fallout 3, Fallout: New Vegas, Skyrim, Fallout 4 and Starfield work as authored when they are content (records, assets, scripts, UI, settings); mods that only work around an original-engine defect are reported as redundant or not applicable and are never required. Compatibility is promised per mechanism, never as a global flag: every mechanism of every mod gets one of five dispositions (D1 works, D2 redundant, D3 not applicable, D4 port, D5 unsupported and tracked), reported before launch, and measured against a local, opt-in conformance corpus whose pass rate has one home in ROADMAP.

**Decisions (§10, all decided 2026-11-03; Q1 is the owner's own answer, Q2–Q9 take the recommendation):**
- **Q1 (owner's answer, neither reading as drafted):** A known unofficial patch is never required and is not loaded: the engine carries its fixes and tells the user the patch is not needed (LMC-FIX-001). Towards the mods that depend on it, the engine mocks its installed state and provides its interfaces: the patch satisfies master lists and presence probes, and the records it adds resolve to engine-provided records (LMC-FIX-004). Script extenders take the draft's reading: extender-dependent mods run through engine-owned services and the extender binary is never loaded (row N1 and LMC-G-003 unchanged). Row T1 becomes D2 with the stand-in.
- **Q2 (recommendation):** `merge` by default, `legacy` per profile, with the per-form multiset rules of LMC-REC-003.
- **Q3 (recommendation):** version and installation probes answer a per-mod, per-family API level from the eager preflight (LMC-SCR-010); this explicitly reverses the SDK plan's rule that probes never return a version.
- **Q4 (recommendation):** the first wave is FNV and Skyrim SE.
- **Q5 (recommendation):** file-backed mod state (JsonUtil, JContainers JSON) is supported, confined to a per-mod data directory with bounded size; this reverses the SDK plan's "deliberately unsupported".
- **Q6 (recommendation):** Tale of Two Wastelands and Enderal form a separate corpus tier measured after Wave 1 passes.
- **Q7 (recommendation):** `intent`-class fixes are on by default, with a per-profile switch, each entry tagged so a disputed one can be turned off alone; this closes builtin-fixes.md Q2.
- **Q8 (recommendation):** profile import covers `plugins.txt`, `loadorder.txt`, MO2 profiles and Vortex deployments.
- **Q9 (recommendation):** data is never blocked, code is never loaded, both are reported.

**Waves (§7.1):** Wave 1 = Fallout: New Vegas, Skyrim SE (LE counted with SE); Wave 2 = Fallout 4, Fallout 3; Wave 3 = Oblivion, Starfield. Phases 1–7 are written against Wave 1; Phase 7's exit starts Wave 2 at Phase 1 for its games. Phase 4 is a parallel track.

**How requirement IDs are placed:** each phase issue lists the IDs PRD §9 names for that phase first, then IDs §9 names for no phase, placed by scope and marked *(by scope)*. An ID in Phase 0 and a later phase means Phase 0 settles its **Phase 0: verify** item or design, and the later phase implements it. Four IDs are in no phase:
- LMC-AST-001: shipped (#6200), nothing to file.
- LMC-AST-006: asset errata belong to [builtin-fixes.md §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/builtin-fixes.md#7-delivery-sequence) Phase 3, beyond the Phases 0–1 that LMC Phase 4 covers; filed with that phase (as is the script-erratum half of LMC-SCR-002).
- LMC-REC-012: FO4 precombines, a Wave 2 game; filed when Wave 2 enters Phase 1, with the *PRP + Scrap Everything* scenario of §7.3.
- LMC-SAV-006: restates non-goal LMC-NG-003 (no legacy saves or cosaves); nothing to build.

Phase issues are listed below. Commits reference them with `Refs #N` and name the requirement IDs they satisfy (`Satisfies LMC-ID-001`); a phase issue closes only when its PRD §9 exit holds.

| Issue | Scope |
|---|---|
| #6669 | Phase 0 — catalog, corpus and the Phase 0 verify list (no engine code) |
| #6670 | Phase 1 — mod profile and the record layer (M46) |
| #6671 | Phase 2 — preflight, explainability and load-order import |
| #6672 | Phase 3 — script compatibility waves |
| #6673 | Phase 4 — built-in fixes for FNV and Skyrim SE (parallel track) |
| #6674 | Phase 5 — animation and body |
| #6675 | Phase 6 — native port programme |
| #6676 | Phase 7 — profile-change semantics and the conformance runner |
