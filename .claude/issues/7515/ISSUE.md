# #7515: TD4-2026-11-28-04: `audit-scripting` cites `DeferredEffects::awaits_movie`; the gate never checks qualified `A::b` spans

https://github.com/matiaszanolli/ByroRedux/issues/7515
labels: low, scripting, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-scripting/SKILL.md:463`; `.claude/commands/_audit-validate.sh` (symbol pass 1/2 and the attribution block)
- **Age**: text from 922072af8 (2026-11-14)
- **Effort**: trivial for the name; small for the gate
- **Description**: No type is called `DeferredEffects`. The gate let it through because both symbol passes read only a span that is one bare identifier (or `IDENT =`).
- **Evidence**: Skill: "the VM sets `DeferredEffects::awaits_movie`". Measured: the field is `DeferredFragmentEffects::awaits_movie` (`crates/scripting/src/fragment/effects/deferred.rs:62`), and `DeferredEffects` appears in no code file. Pass 1 is ``grep -rhoE '`[A-Za-z][A-Za-z0-9_]{6,}`'``. The attribution block says "An identifier found nowhere is left to the symbol advisory above", but that advisory never sees a `::` span. TD4-02's `PersistentReferenceStates::pair_rows` passed the same way (and its leaf also survives in a comment, which the corpus counts).
- **Impact**: Qualified names, a common citation form in these skills, can rot without any gate signal.
- **Suggested Fix**: Fix the name. Have the gate split `A::b` spans and check each repo-owned segment, with a small allowlist for external ones (`NiKFMTool`, `PscCoder`, `SpatialTrackHandle::set_send`). My one-off scan of such spans, matched against comment-stripped code, flagged few real candidates: these two, plus wildcard test names that do resolve and external or historical names.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
