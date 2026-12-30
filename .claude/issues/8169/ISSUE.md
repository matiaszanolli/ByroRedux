# #8169: INC-001: Item wear PRD revision 5 changes approved repair rules in a tracking update

Labels: documentation, low, tech-debt, inventory, game:fnv, doc-rot

From `docs/audits/AUDIT_INCREMENTAL_2026-12-30.md` (INC-001, Tech-debt 3). The finding comes from local changes against 56c56ebbb. Reproduce with the working-tree changes described below.

**Location**  
`docs/prd/item-wear-field-repair.md:77-82`, lines 140–145 and 163–164

**Changed in**  
`docs/prd/item-wear-field-repair.md` (working tree)

**Description**  
Revision 5 describes a tracking edit. The diff also rewrites the approved revision 4 entry, reopens verified wear amounts and replaces the skill-based repair formula with donor condition minus a loss. Q3 now calls the choice a recommendation immediately above its decision.

**Evidence**  
Compare HEAD revision 4 with the working copy. The implementation reads fDamageToWeaponValue in `byroredux/src/item_condition.rs:93-98` and checks the repair family and uses the repair settings in field_repair at lines 249–315. The log rules in `docs/prd/README.md:275-278` require recording requirement changes and reopening review for changed promises.

**Impact**  
A maintainer following the edited specification could replace the shipped calculation while believing the owner approved that change.

**Related**  
#8147, #8157 and #8160 cover implementation and verification. This finding concerns the approval record.

**Suggested Fix**  
Preserve the original revision 4 record and restore its requirements for a tracking-only update. If the rule changes are intentional, document them explicitly in a new revision for review.

## Completeness Checks

- [ ] **SIBLING** Check the ammunition recovery and enemy health PRDs for similar changes to approved revisions.
- [ ] **TESTS** Compare revision 4 with commit 56c56ebbb and run `python3 scripts/check-prd-conformance.py`. Check for edits to earlier approval rows even when revision dates match.
