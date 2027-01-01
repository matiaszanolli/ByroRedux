# #8171: PAR-D5-2026-12-30-01: MenuXml consumes GMST entities before the resolver can use them

**Labels** bug, game:fnv, game:fo3, import-pipeline, medium, ui

**Source report** `docs/audits/AUDIT_PARSERS_2026-12-30.md` at `61b973bb2`

**Severity** MEDIUM

**Dimension** Decode-Consumer Wiring

## Location

`crates/menuxml/src/parse.rs:226-270`, `crates/menuxml/src/parse.rs:448-471`, `crates/menuxml/src/eval.rs:219-223`, `crates/menuxml/src/eval.rs:481-511`

## Trigger Input

A normal FO3 or New Vegas menu trait with a GMST string entity such as `&-sCancel;`. The New Vegas inventory menu uses this spelling in the checked-in census at `docs/data/game-ui/menu-string-refs-fnv.tsv`.

## Description

The scanner expands `&-sCancel;` into bare `-sCancel` under the menu-class rule. The evaluator only recognizes the original delimited spelling. If the token does reach the evaluator intact, removing `-s` also strips the `s` from the setting's editor ID.

## Evidence

A standalone probe built against the current crate parsed a one-label menu and supplied a resolver. A control resolver keyed to `Cancel` resolved the intact token directly, while both the parsed and evaluated trait were `Str("-sCancel")`. A resolver keyed to the correct `sCancel` returned `0` even on the intact token. `LoadedCellIndex::game_setting_string` calls the exact EditorID lookup, with case folding, in `crates/plugin/src/esm/records/index.rs:1457-1474`.

## Impact

Shipped and modded menu documents cannot resolve these references through the new hook. A hard-coded label or driver override can hide the defect on an individual page.

## Related

GUI-FONT-005, #6665, 002e5c475.

## Suggested Fix

Preserve GMST entities through parsing, retain the editor ID's leading `s`, and run a document-to-evaluated-value test with an authored setting. Verify authored text arguments as well as the simple trait path.

## Completeness Checks

- [ ] **SIBLING** Check both literal traits and operator arguments, including ordinary menu-class entities.
- [ ] **TESTS** Resolve an authored `&-sCancel;` through the parser and evaluator using the `sCancel` setting.
