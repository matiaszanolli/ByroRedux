# #8174: PAR-D4-2026-12-30-01: The strict FUZE probe ignores a missing configured Skyrim data path

**Labels** audio, bug, game:skyrim, low, test-gap

**Source report** `docs/audits/AUDIT_PARSERS_2026-12-30.md` at `61b973bb2`

**Severity** LOW

**Dimension** Corpus Gates

## Location

`crates/audio/src/fuz.rs:104-128`

## Trigger Input

An explicit nonempty `BYROREDUX_SKYRIMSE_DATA` pointing to a nonexistent directory, with the developer's fallback Skyrim install present.

## Description

The test filters out the configured directory before consulting the reference install. Strict mode reports a missing directory only if both paths fail.

## Evidence

`cargo test --release -p byroredux-audio --lib real_voice_line_parses_and_decodes` ran and passed with strict mode enabled and `BYROREDUX_SKYRIMSE_DATA` set to a verified nonexistent scratch path. An explicit valid override passed as well. This test is a default-lane test. A run with `--ignored` selects zero cases.

## Impact

A developer can get a green strict result for the wrong install, hiding regressions specific to the requested data set. The separate voice-corpus job uses a binding override.

## Related

#3850 and #7890. The missing archive inside a valid directory still fails strictly.

## Suggested Fix

Treat a nonempty override as binding, like the FaceGen corpus helper, and fail with its path when it is absent under strict mode.

## Completeness Checks

- [ ] **SIBLING** Compare override handling with the voice corpus and FaceGen helpers.
- [ ] **TESTS** Cover absent, valid and invalid overrides under strict mode with a fallback install present.
