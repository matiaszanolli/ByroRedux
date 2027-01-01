# #8188: Clarify the locked-door controller result in Door Runtime acceptance

[GitHub issue](https://github.com/matiaszanolli/ByroRedux/issues/8188) · State at fetch: open · Labels: documentation

Follow-up from the review of `docs/prd/door-runtime.md`.

The Oblivion live scenario in §7.2 says the door is “shut without the key with the controller passing.” That leaves unclear whether the controller should pass a closed, locked door and conflicts with the closed-door collision promise.

## Acceptance criteria
- [ ] State that a keyless activation leaves the door shut and the controller blocked.
- [ ] State separately that a keyed activation opens the door and the controller can pass.
- [ ] Keep the referenced live scene, reference, key, and snap-door checks intact.
- [ ] Run `python3 scripts/check-prd-conformance.py docs/prd/door-runtime.md --strict` and retain a passing gate.

Related: #7057, #7059.
