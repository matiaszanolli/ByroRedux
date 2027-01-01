# #8185: M42 Phase 0 verify: original condition outside catalog eval (§6 row 3)

[GitHub issue](https://github.com/matiaszanolli/ByroRedux/issues/8185) · State at fetch: open · Labels: enhancement, ai, scripting, game:fnv, game:fo3, game:fo4, game:skyrim

PRD `docs/prd/ai-packages-completion.md` §6 row 3 / Phase 0 verify table.

Legacy evaluation of a condition outside ByroRedux's catalog is Phase 0 verify when required for parity: observe the specific condition function in an original-game fixture with both true and false inputs. Lists with an uncatalogued function pass (fail-open), except procedures that take control of the actor (#5376 rule).

**Status:** open verify item from Phase 0 (#6655).
