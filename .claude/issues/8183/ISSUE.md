# M42 Phase 0 verify: zero-duration schedule window outside Oblivion Travel/Follow/Accompany (AIP-SCHED-003)

[GitHub issue #8183](https://github.com/matiaszanolli/ByroRedux/issues/8183) · enhancement, ai, game:fnv, game:fo3, game:fo4, game:skyrim, esm-plugin

PRD `docs/prd/ai-packages-completion.md` §5.6 AIP-SCHED-003 / Phase 0 verify table.

A zero-duration window MUST stay unselectable until its meaning is sourced, and each such package MUST produce a decline line with reason `unsourced-semantics`. The three Oblivion types (Travel, Follow, Accompany) are closed via the CS. The vanilla masters author the window on other types too (Find, UseItemAt among them) and on FO3 and FNV, which those pages do not describe.

**What settles it:** an editor page for the type and game, or such a package observed live.

**Status:** open verify item from Phase 0 (#6655).
