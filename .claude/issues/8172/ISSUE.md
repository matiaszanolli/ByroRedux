# #8172: PAR-D2-2026-12-30-01: A rejected lip sidecar hides a lower-priority usable copy

**Labels** audio, bug, dialogue, import-pipeline, medium

**Source report** `docs/audits/AUDIT_PARSERS_2026-12-30.md` at `61b973bb2`

**Severity** MEDIUM

**Dimension** Error Semantics

## Location

`byroredux/src/asset_provider/audio.rs:144-185`, `crates/audio/src/cache.rs:516-536`

## Trigger Input

A voice with no usable embedded lip and two matching sidecars in the active archive or loose-file order. The newer sidecar is from an incomplete export and the lower-priority one decodes.

## Description

`extract_ranked` keeps looking after a read or size rejection. Lip decoding is checked only after it returns the first readable candidate, so a rejection at that point discards the selected result and ends the sidecar search.

## Evidence

`extract_dialogue` runs its decode filter on the returned bytes at lines 153–156. This filter runs after the final ranked lookup, even when `minimum_rank` is zero. The cache uses a bounded embedded payload only when the sidecar result is empty. In the related case of an embedded payload that the provider judged defective, the provider still returns the unchanged FUZE and the cache can retain those bytes. This finding comes from source tracing. The existing `only_a_defective_lip_is_dropped` unit test covers the classification helper alone.

## Impact

The dialogue plays without the lip curves that are available in the lower-priority source. The warning identifies the broken file after the selection has ended.

## Related

#7889 and LMC-AST-009.

## Suggested Fix

Apply the lip acceptance check inside the ranked lookup and retain the minimum-rank policy for usable embedded data. Pass the chosen payload or an explicit refusal through the cache boundary. Test a layered voice with no embedded lip and a valid lower-priority sidecar.

## Completeness Checks

- [ ] **SIBLING** Check embedded FUZE fallback and both loose and archive sidecars.
- [ ] **TESTS** Verify a rejected override falls through to a valid eligible sidecar and respects embedded-lip priority.
