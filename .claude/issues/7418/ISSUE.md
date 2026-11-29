# #7418: M39: verify what iTexMipMapSkip and iTexMipMapMinimum do in Fallout: New Vegas (TXS-NG-006)

https://github.com/matiaszanolli/ByroRedux/issues/7418
labels: documentation, game:fnv

Part of #6626. This is the open **Phase 0: verify** item in [Texture Streaming PRD §1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/texture-streaming.md#1-product-thesis).

Low priority: no engine behaviour depends on the answer. TXS-NG-006 already says Redux honours neither key. The result only affects what the PRD says about the original game.

## Question
Does Fallout: New Vegas read `iTexMipMapSkip` and `iTexMipMapMinimum`, and what does each do?

## What we know
All values are in `[Display]`.

| Source | `iTexMipMapSkip` | `iTexMipMapMinimum` |
|---|---|---|
| GECK wiki, *INI Settings*, default column (local dump `geckwiki/(main)/INI Settings.wiki`) | 0 | 0 |
| Installed `Fallout_default.ini` (Steam copy) | not present | 0 |
| Installed `low.ini` | 1 | 4 |
| Installed `medium.ini`, `high.ini`, `VeryHigh.ini` | 0 | 4 |

- The GECK wiki page covers both used and unused settings. The lines checked give no description of either key.
- The four preset file names suggest the launcher's quality levels. This has not been confirmed.
- Shipping a value in a file does not show that the game reads it.
- A search of the local wiki dumps for `iTexMipMapSkip` found it only in the Oblivion pages and this GECK list. The CS wiki describes Oblivion's key as the texture-quality setting; that does not establish what FNV does.

Do not assume what the number in `iTexMipMapMinimum` measures.

## Ways to settle it
Either is enough:
1. **A documented source** that states the effect, such as the online GECK wiki or documentation or source from xEdit or a script extender project.
2. **Captures of the original game:** change one key at a time and compare screenshots from the same save and camera position. Record which INI files were edited and the values in each, since this issue does not establish which file takes precedence.

Do not decode or disassemble the game executable (owner's rule, 2026-11-20).

## Acceptance Criteria
- [ ] TXS-NG-006: for each key, record whether it changes textures in FNV and how, with the source or captures; if that cannot be established, record it as unverified and list what was tried
- [ ] PRD §1 records the shipped values above and replaces the **Phase 0: verify** text with the result or the declared gap
- [ ] TXS-NG-006's wording is updated if the result calls for it
- [ ] The PRD revision adds a §12 row and passes `scripts/check-prd-conformance.py docs/prd/texture-streaming.md --strict`

